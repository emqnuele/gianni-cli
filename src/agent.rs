//! The agent loop: build context, stream the model, run tools, repeat.

use crate::api::{ApiError, Client, Event};
use crate::config::{Config, Mode};
use crate::context::{self, Env};
use crate::permissions::{self, Decision, Kind, Policy};
use crate::session::{Message, Session, Usage};
use crate::tools::{self, Ctx};
use crate::ui::{self, markdown::MdStream, select, spinner, theme};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use tokio::sync::watch;

// ───────────────────────────── interrupts ─────────────────────────────

static TURN_ACTIVE: AtomicBool = AtomicBool::new(false);
static INTERRUPTS: OnceLock<watch::Sender<u64>> = OnceLock::new();

fn interrupts() -> &'static watch::Sender<u64> {
    INTERRUPTS.get_or_init(|| watch::channel(0).0)
}

/// Install the ctrl+c handler: interrupts the running turn, or exits when idle.
pub fn install_signal_handler() {
    tokio::spawn(async {
        loop {
            if tokio::signal::ctrl_c().await.is_err() {
                return;
            }
            if TURN_ACTIVE.load(Ordering::SeqCst) {
                interrupts().send_modify(|v| *v += 1);
            } else {
                ui::restore_terminal();
                eprintln!();
                std::process::exit(130);
            }
        }
    });
}

async fn interrupted(rx: &mut watch::Receiver<u64>) {
    if rx.changed().await.is_err() {
        std::future::pending::<()>().await;
    }
}

// ───────────────────────────── agent ─────────────────────────────

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Done,
    Stopped,
    Interrupted,
    Error,
}

pub struct Agent {
    pub cfg: Config,
    pub client: Client,
    pub session: Session,
    pub mode: Mode,
    pub env: Env,
    pub tools_enabled: bool,
    pub can_prompt: bool,
    pub include_history: bool,
    pub show_reasoning: bool,
    pub last_answer: String,
    pub last_turn_usage: Usage,
    /// Session spending cap in USD.
    pub budget: Option<f64>,
    budget_ack: f64,
    checkpoints: Arc<Mutex<Vec<crate::session::Checkpoint>>>,
    todos: Arc<Mutex<Vec<crate::session::Todo>>>,
}

impl Agent {
    pub fn new(cfg: Config, session: Session, mode: Mode, cwd: &Path) -> Agent {
        let client = Client::new(&cfg.base_url, cfg.api_key.as_deref().unwrap_or(""));
        let checkpoints = Arc::new(Mutex::new(session.checkpoints.clone()));
        let todos = Arc::new(Mutex::new(session.todos.clone()));
        let show_reasoning = cfg.show_reasoning;
        Agent {
            client,
            env: Env::gather(cwd),
            mode,
            tools_enabled: true,
            can_prompt: theme::interactive() && crossterm::terminal::size().is_ok(),
            include_history: true,
            show_reasoning,
            last_answer: String::new(),
            last_turn_usage: Usage::default(),
            budget: cfg.budget,
            budget_ack: 0.0,
            checkpoints,
            todos,
            cfg,
            session,
        }
    }

    pub fn cwd(&self) -> &Path {
        &self.env.cwd
    }

    pub fn context_len(&self) -> usize {
        crate::models::context_len(&self.cfg.model)
    }

    pub fn provider(&self) -> crate::billing::Provider {
        crate::billing::Provider::of(&self.cfg.base_url)
    }

    /// Tokens of context in use: what the model reported on the last
    /// request, or an estimate of what the next request will carry.
    pub fn context_used(&self) -> usize {
        if self.session.context_tokens > 0 {
            return self.session.context_tokens as usize;
        }
        self.overhead_tokens() + self.session.est_tokens()
    }

    /// System prompt + tool schemas, estimated.
    pub fn overhead_tokens(&self) -> usize {
        static TOOLS: OnceLock<usize> = OnceLock::new();
        let tools = *TOOLS.get_or_init(|| tools::definitions().to_string().len() / 4);
        self.system_prompt().len() / 4 + if self.tools_enabled { tools } else { 0 }
    }

    /// Record the usage of one request: cost (estimated when the provider
    /// doesn't report it), per-model split and context size.
    fn record_usage(&mut self, u: &Usage, model: &str) {
        let mut u = u.clone();
        if u.cost == 0.0 && !self.provider().reports_cost() && !self.provider().is_free() {
            u.cost = crate::models::estimate_cost(model, u.prompt_tokens, u.cached_tokens, u.completion_tokens).unwrap_or(0.0);
        }
        self.last_turn_usage.add(&u);
        self.session.usage.add(&u);
        self.session.by_model.entry(model.to_string()).or_default().add(&u);
        self.publish_stats();
    }

    /// Push context and spending to the live spinner.
    pub fn publish_stats(&self) {
        spinner::set_stats(spinner::Stats {
            turn_cost: self.last_turn_usage.cost,
            session_cost: self.session.usage.cost,
            estimated: !self.provider().reports_cost(),
            ctx_used: self.context_used(),
            ctx_max: self.context_len(),
        });
    }

    fn sync_session(&mut self) {
        self.session.checkpoints = self.checkpoints.lock().unwrap().clone();
        self.session.todos = self.todos.lock().unwrap().clone();
    }

    pub fn save(&mut self) {
        self.sync_session();
        self.session.save();
    }

    pub fn reset(&mut self) {
        self.save();
        let cwd = self.cwd().display().to_string();
        self.session = Session::new(&cwd);
        *self.checkpoints.lock().unwrap() = vec![];
        *self.todos.lock().unwrap() = vec![];
        Session::forget_terminal();
    }

    pub fn checkpoints(&self) -> Arc<Mutex<Vec<crate::session::Checkpoint>>> {
        self.checkpoints.clone()
    }

    pub fn system_prompt(&self) -> String {
        context::system_prompt(&self.env, self.session.summary.as_deref())
    }

    /// Run one user turn to completion.
    pub async fn turn(&mut self, input: &str, stdin: Option<String>) -> Outcome {
        TURN_ACTIVE.store(true, Ordering::SeqCst);
        let mut rx = interrupts().subscribe();
        let started = Instant::now();
        self.last_turn_usage = Usage::default();
        self.publish_stats();
        let out = self.turn_inner(input, stdin, &mut rx).await;
        TURN_ACTIVE.store(false, Ordering::SeqCst);
        spinner::stop();
        self.save();
        if out == Outcome::Interrupted {
            ui::line(&format!("{} {}", theme::warn("■"), theme::muted("interrotto")));
        }
        self.footer(started);
        if started.elapsed().as_secs() >= 20 {
            ui::notify(if out == Outcome::Done { "ho finito" } else { "mi serve il tuo intervento" });
        }
        crate::billing::refresh_bg(&self.client, 0);
        out
    }

    fn footer(&self, started: Instant) {
        let u = &self.last_turn_usage;
        if !theme::interactive() || u.requests == 0 || !theme::prefs().footer {
            return;
        }
        let mut parts = vec![];
        if u.prompt_tokens + u.completion_tokens > 0 {
            parts.push(format!("↑ {}", theme::human_tokens(u.prompt_tokens)));
            parts.push(format!("↓ {}", theme::human_tokens(u.completion_tokens)));
        }
        if u.cached_tokens > 0 {
            parts.push(format!("cache {}%", u.cached_tokens * 100 / u.prompt_tokens.max(1)));
        }
        if u.cost > 0.0 {
            let total = self.session.usage.cost;
            let est = if self.provider().reports_cost() { "" } else { "~" };
            if total > u.cost + 1e-9 {
                parts.push(format!("{est}{} (sessione {est}{})", crate::billing::money(u.cost), crate::billing::money(total)));
            } else {
                parts.push(format!("{est}{}", crate::billing::money(u.cost)));
            }
        }
        let used = self.context_used();
        let max = self.context_len();
        parts.push(format!("contesto {}%", used * 100 / max.max(1)));
        parts.push(theme::human_duration(started.elapsed()));
        ui::line(&theme::faint(&format!("  {}", parts.join(" · "))));
    }

    async fn turn_inner(&mut self, input: &str, stdin: Option<String>, rx: &mut watch::Receiver<u64>) -> Outcome {
        // keep the conversation inside the model's window
        let ctx_len = self.context_len();
        let threshold = self.cfg.auto_compact as usize;
        let used = self.context_used();
        if threshold > 0 && used * 100 > ctx_len * threshold && self.session.messages.len() > 4 {
            ui::info(&format!(
                "contesto al {}%: compatto la conversazione (soglia {threshold}%, /autocompact per cambiarla)",
                used * 100 / ctx_len.max(1)
            ));
            match self.compact(None).await {
                Ok((before, after)) => ui::success(&format!(
                    "compattata: {} → {} token",
                    theme::human_tokens(before as u64),
                    theme::human_tokens(after as u64)
                )),
                Err(e) => ui::warn(&format!("compattazione non riuscita: {e}")),
            }
        }

        let first_turn = self.session.messages.is_empty();
        let hidden_before = crate::privacy::total();
        let (ctx_block, seen) =
            context::turn_context(self.cwd(), self.cfg.history_lines, self.session.shell_seen, first_turn, self.include_history).await;
        self.session.shell_seen = seen;
        let attachments = attachments(input, stdin.as_deref(), self.cwd());
        let content =
            if attachments.is_empty() { format!("{ctx_block}\n\n{input}") } else { format!("{ctx_block}\n\n{attachments}\n\n{input}") };
        let (content, _) = crate::privacy::scrub(&content);
        let hidden = crate::privacy::total() - hidden_before;
        if hidden > 0 {
            ui::line(&theme::faint(&format!("  🔒 {} prima dell'invio", hidden_label(hidden))));
        }
        if self.session.title.is_none() {
            self.session.title = Some(theme::truncate(input.lines().next().unwrap_or(""), 80));
        }
        self.session.turn += 1;
        let user_index = self.session.messages.len();
        self.session.messages.push(Message::user(content));
        self.last_answer.clear();

        let mut after_tools = false;
        let max_steps = self.cfg.max_steps.max(1);
        for _step in 0..max_steps {
            if !self.budget_ok() {
                return Outcome::Stopped;
            }
            self.publish_stats();
            let body = self.request_body();
            spinner::start(if after_tools { ui::brand::after_tools() } else { ui::brand::thinking() });
            let mut md = MdStream::new();
            let mut text_started = false;
            let mut streamed = String::new();
            let mut reasoning_shown = false;
            let show_reasoning = self.show_reasoning;
            let gap_before_text = after_tools;
            let mut on_event = |ev: Event| match ev {
                Event::Text(t) => {
                    if !text_started {
                        spinner::stop();
                        if reasoning_shown {
                            ui::blank();
                            reasoning_shown = false;
                        }
                        if gap_before_text {
                            ui::blank();
                        }
                        text_started = true;
                    }
                    streamed.push_str(t);
                    md.push(t);
                }
                Event::Reasoning(r) => {
                    if show_reasoning && theme::interactive() {
                        spinner::stop();
                        use std::io::Write;
                        let _ = std::io::stderr().write_all(theme::Style::new().fg(theme::pal().faint).italic().paint(r).as_bytes());
                        reasoning_shown = true;
                    } else {
                        spinner::set_label("Ragiono");
                        spinner::add_tokens((r.len() as u64 / 4).max(1));
                    }
                }
                Event::ToolStart { name } => {
                    if text_started {
                        md.finish();
                        text_started = false;
                    }
                    let (title, _) = tools::describe(name, &Value::Null, Path::new("."));
                    spinner::start(&format!("Preparo: {}", title.to_lowercase()));
                }
                Event::ToolArgs { len } => spinner::add_tokens((len as u64 / 4).max(1)),
                Event::Retry { attempt, wait, why } => {
                    spinner::start(&format!("Riprovo tra {}s ({attempt}/4)", wait.as_secs().max(1)));
                    spinner::set_detail(why);
                }
            };

            let res = tokio::select! {
                r = self.client.stream(&body, &mut on_event) => Some(r),
                _ = interrupted(rx) => None,
            };
            md.finish();
            spinner::stop();
            if reasoning_shown {
                ui::blank();
            }

            let reply = match res {
                None => {
                    // keep whatever was streamed so the conversation stays coherent
                    if !streamed.trim().is_empty() {
                        self.session.messages.push(Message::assistant(format!("{streamed}\n\n[interrupted by the user]")));
                        self.last_answer = streamed;
                    } else if self.session.messages.len() == user_index + 1 {
                        self.session.messages.truncate(user_index);
                        self.session.turn -= 1;
                    }
                    return Outcome::Interrupted;
                }
                Some(Err(ApiError::NoTools(msg))) if self.tools_enabled => {
                    ui::warn(&format!(
                        "il modello {} non supporta gli strumenti: rispondo senza ({})",
                        self.cfg.model,
                        theme::truncate(&msg, 80)
                    ));
                    self.tools_enabled = false;
                    continue;
                }
                Some(Err(e)) => {
                    ui::error(&e.to_string());
                    if self.session.messages.len() == user_index + 1 {
                        self.session.messages.truncate(user_index);
                        self.session.turn -= 1;
                    }
                    return Outcome::Error;
                }
                Some(Ok(r)) => r,
            };
            let model = self.cfg.model.clone();
            if let Some(u) = &reply.usage {
                self.record_usage(u, &model);
                self.session.context_tokens = u.prompt_tokens + u.completion_tokens;
                self.publish_stats();
            } else {
                self.last_turn_usage.requests += 1;
                self.session.context_tokens = 0;
            }

            if reply.tool_calls.is_empty() {
                if reply.text.trim().is_empty() {
                    ui::warn("il modello ha restituito una risposta vuota");
                } else {
                    let mut m = Message::assistant(reply.text.clone());
                    m.reasoning_details = reply.reasoning_details;
                    self.session.messages.push(m);
                    self.last_answer = reply.text;
                }
                if reply.finish_reason.as_deref() == Some("length") {
                    ui::warn("risposta troncata dal limite di token del modello; scrivi \"continua\"");
                }
                return Outcome::Done;
            }

            let mut m = Message::assistant(reply.text.clone());
            m.tool_calls = Some(reply.tool_calls.clone());
            m.reasoning_details = reply.reasoning_details;
            self.session.messages.push(m);
            if !reply.text.trim().is_empty() {
                self.last_answer = reply.text.clone();
            }

            match self.run_tools(&reply.tool_calls, rx).await {
                ToolsOutcome::Continue | ToolsOutcome::Feedback => {}
                ToolsOutcome::Stop => return Outcome::Stopped,
                ToolsOutcome::Interrupted => return Outcome::Interrupted,
            }
            self.save();
            after_tools = true;
        }
        ui::warn(&format!("raggiunto il limite di {max_steps} passi: scrivi \"continua\" per proseguire"));
        Outcome::Done
    }

    /// Session spending cap: past it, ask before every further request.
    fn budget_ok(&mut self) -> bool {
        let Some(cap) = self.budget else { return true };
        let spent = self.session.usage.cost;
        if spent < cap || self.budget_ack >= spent {
            return true;
        }
        spinner::stop();
        ui::warn(&format!("budget della sessione superato: spesi {} su {}", crate::billing::money(spent), crate::billing::money(cap)));
        if !self.can_prompt {
            return false;
        }
        let opts = [
            select::Opt::new("Continua (te lo richiedo a ogni passo)"),
            select::Opt::new("Alza il budget del 50% e continua"),
            select::Opt::new("Fermati qui"),
        ];
        match tokio::task::block_in_place(|| select::select(&opts, 0, "/budget per cambiarlo")) {
            select::Choice::Pick(0) => {
                self.budget_ack = spent;
                true
            }
            select::Choice::Pick(1) => {
                self.budget = Some(cap * 1.5);
                true
            }
            _ => false,
        }
    }

    fn tool_ctx(&self) -> Ctx {
        Ctx {
            cwd: self.cwd().to_path_buf(),
            turn: self.session.turn,
            checkpoints: self.checkpoints.clone(),
            todos: self.todos.clone(),
            live: theme::interactive(),
        }
    }

    async fn run_tools(&mut self, calls: &[crate::session::ToolCall], rx: &mut watch::Receiver<u64>) -> ToolsOutcome {
        let policy = Policy::new(&self.cfg.permissions, self.mode);
        let ctx = self.tool_ctx();
        let n = calls.len();
        let mut results: Vec<Option<String>> = vec![None; n];
        let parsed: Vec<Result<Value, String>> = calls
            .iter()
            .map(|c| {
                let a = c.function.arguments.trim();
                if a.is_empty() {
                    return Ok(json!({}));
                }
                let mut v = serde_json::from_str::<Value>(a)
                    .map_err(|e| format!("invalid JSON arguments ({e}); re-send the call with valid JSON"))?;
                // the model only ever saw placeholders: put the real secrets back locally
                if matches!(c.function.name.as_str(), "write_file" | "edit_file") {
                    crate::privacy::restore_args(&mut v)?;
                }
                Ok(v)
            })
            .collect();
        let known = |name: &str| {
            matches!(
                name,
                "read_file"
                    | "list_dir"
                    | "find_files"
                    | "grep"
                    | "write_file"
                    | "edit_file"
                    | "run_command"
                    | "run_code"
                    | "fetch_url"
                    | "web_search"
                    | "todo_write"
            )
        };

        let mut outcome = ToolsOutcome::Continue;
        let mut i = 0;
        while i < n {
            if outcome != ToolsOutcome::Continue {
                results[i] = Some("Skipped: the user stopped this sequence of actions.".into());
                i += 1;
                continue;
            }
            // batch of consecutive auto-allowed read-only calls → run in parallel
            let mut batch = Vec::new();
            while i < n {
                let name = calls[i].function.name.as_str();
                let Ok(args) = &parsed[i] else { break };
                let k = tools::kind(name);
                let parallel = known(name) && matches!(k, Kind::Read) || name == "web_search";
                if !parallel || policy.check(name, k, args, ctx.cwd.as_path(), &self.session.rules) != Decision::Allow {
                    break;
                }
                batch.push(i);
                i += 1;
            }
            if !batch.is_empty() {
                if batch.len() > 1 {
                    spinner::start(&format!("Eseguo {} operazioni in parallelo", batch.len()));
                } else {
                    let (t, d) = tools::describe(&calls[batch[0]].function.name, parsed[batch[0]].as_ref().unwrap(), &ctx.cwd);
                    spinner::start(&t);
                    spinner::set_detail(&d);
                }
                let futs = batch.iter().map(|&j| {
                    let ctx = ctx.clone();
                    let name = calls[j].function.name.clone();
                    let args = parsed[j].clone().unwrap();
                    async move { tools::execute(&name, &args, &ctx).await }
                });
                let res = tokio::select! {
                    r = futures_util::future::join_all(futs) => Some(r),
                    _ = interrupted(rx) => None,
                };
                spinner::stop();
                let Some(outs) = res else {
                    for &j in &batch {
                        results[j] = Some("Interrupted by the user.".into());
                    }
                    outcome = ToolsOutcome::Interrupted;
                    continue;
                };
                for (&j, out) in batch.iter().zip(outs) {
                    let (t, d) = tools::describe(&calls[j].function.name, parsed[j].as_ref().unwrap(), &ctx.cwd);
                    ui::tool_header(&t, &d);
                    let (content, summary) = sealed(&out);
                    ui::tool_result(out.ok, &summary, &out.preview);
                    results[j] = Some(content);
                }
                continue;
            }

            // single call with permission check
            let call = &calls[i];
            let name = call.function.name.as_str();
            let args = match &parsed[i] {
                Ok(a) => a.clone(),
                Err(e) => {
                    ui::tool_header(name, "");
                    ui::tool_result(false, "argomenti non validi", &[]);
                    results[i] = Some(format!("Error: {e}"));
                    i += 1;
                    continue;
                }
            };
            if !known(name) {
                ui::tool_header(name, "");
                ui::tool_result(false, "strumento sconosciuto", &[]);
                results[i] = Some(format!("Error: unknown tool `{name}`. Available: read_file, list_dir, find_files, grep, edit_file, write_file, run_command, run_code, fetch_url, web_search, todo_write."));
                i += 1;
                continue;
            }
            let k = tools::kind(name);
            let (title, detail) = tools::describe(name, &args, &ctx.cwd);
            let mut prompted = false;
            match policy.check(name, k, &args, &ctx.cwd, &self.session.rules) {
                Decision::Allow => {}
                Decision::Deny(why) => {
                    ui::tool_header(&title, &detail);
                    ui::tool_result(false, &why, &[]);
                    results[i] =
                        Some(format!("Denied by permission policy: {why}. Do not retry; tell the user what you would do instead."));
                    i += 1;
                    continue;
                }
                Decision::Ask { reason } => {
                    prompted = true;
                    match self.ask(name, k, &args, &title, &detail, reason.as_deref()) {
                        Approval::Yes => {}
                        Approval::Always(rule) => {
                            if !self.session.rules.contains(&rule) {
                                self.session.rules.push(rule);
                            }
                        }
                        Approval::Feedback(text) => {
                            results[i] = Some(format!("The user declined this action and said: \"{text}\". Follow their instructions."));
                            ui::hint(&format!("✎ {text}"));
                            outcome = ToolsOutcome::Feedback;
                            i += 1;
                            continue;
                        }
                        Approval::No => {
                            results[i] = Some("The user declined this action. Stop and wait for their instructions.".into());
                            ui::hint("rifiutato");
                            outcome = ToolsOutcome::Stop;
                            i += 1;
                            continue;
                        }
                        Approval::Unavailable => {
                            results[i] = Some("This action needs the user's approval but gianni is running non-interactively. Do not retry: tell the user exactly what you would run/change so they can do it, or suggest re-running with --yes.".into());
                            ui::tool_header(&title, &detail);
                            ui::tool_result(false, "serve conferma (non interattivo: usa --yes)", &[]);
                            i += 1;
                            continue;
                        }
                        Approval::Interrupt => {
                            results[i] = Some("Interrupted by the user.".into());
                            outcome = ToolsOutcome::Interrupted;
                            i += 1;
                            continue;
                        }
                    }
                }
            }
            if !prompted {
                ui::tool_header(&title, &detail);
            }
            spinner::start(match k {
                Kind::Exec => "In esecuzione",
                Kind::Network => "Scarico",
                Kind::Write => "Scrivo",
                _ => "Lavoro",
            });
            let res = tokio::select! {
                r = tools::execute(name, &args, &ctx) => Some(r),
                _ = interrupted(rx) => None,
            };
            spinner::stop();
            match res {
                None => {
                    ui::tool_result(false, "interrotto", &[]);
                    results[i] = Some("Interrupted by the user before completion.".into());
                    outcome = ToolsOutcome::Interrupted;
                }
                Some(out) => {
                    // the approval card already showed the diff
                    let preview = if prompted && k == Kind::Write { vec![] } else { out.preview.clone() };
                    let (content, summary) = sealed(&out);
                    ui::tool_result(out.ok, &summary, &preview);
                    results[i] = Some(content);
                }
            }
            i += 1;
        }

        for (c, r) in calls.iter().zip(results) {
            let content = r.unwrap_or_else(|| "Skipped.".into());
            self.session.messages.push(Message::tool(&c.id, &c.function.name, tools::clip(&content, tools::MAX_OUTPUT)));
        }
        if outcome == ToolsOutcome::Feedback {
            ToolsOutcome::Continue
        } else {
            outcome
        }
    }

    fn ask(&mut self, name: &str, kind: Kind, args: &Value, title: &str, detail: &str, reason: Option<&str>) -> Approval {
        if !self.can_prompt {
            return Approval::Unavailable;
        }
        ui::tool_header(title, detail);
        let preview = tools::approval_preview(name, args, self.cwd());
        for p in &preview {
            ui::line(&format!("    {p}"));
        }
        if let Some(r) = reason {
            ui::line(&format!("  {} {}", theme::warn("▲"), theme::warn(r)));
        }
        let always = permissions::always_rule(name, kind, args).filter(|_| reason.is_none() || kind != Kind::Exec);
        let question = match kind {
            Kind::Write => "Applico la modifica?",
            Kind::Network => "Scarico la pagina?",
            Kind::Read => "Lo leggo? (i valori che riconosco come segreti restano oscurati)",
            _ => "Eseguo?",
        };
        ui::line(&format!("  {}", theme::bold(question)));
        let mut opts = vec![select::Opt::new("Sì")];
        if let Some((_, label)) = &always {
            opts.push(select::Opt::new(format!("Sì, e non chiedere più per {label} in questa sessione")));
        }
        opts.push(select::Opt::with_feedback("No, e di' a gianni cosa fare:"));
        let no_idx = opts.len() - 1;
        let choice = tokio::task::block_in_place(|| select::select(&opts, 0, "↑↓ scegli · invio conferma · esc rifiuta"));
        // drop the question line
        if theme::interactive() {
            use std::io::Write;
            let _ = std::io::stderr().write_all(b"\x1b[1A\r\x1b[2K");
        }
        match choice {
            select::Choice::Pick(0) => Approval::Yes,
            select::Choice::Pick(i) if i == no_idx => Approval::No,
            select::Choice::Pick(_) => match always {
                Some((rule, _)) => Approval::Always(rule),
                None => Approval::Yes,
            },
            select::Choice::Feedback(_, text) => Approval::Feedback(text),
            select::Choice::Cancel => Approval::No,
            select::Choice::Interrupt => Approval::Interrupt,
        }
    }

    /// Messages in API shape, trimmed to the context budget.
    pub fn request_body(&self) -> Value {
        let model = self.cfg.model.clone();
        let anthropic = model.starts_with("anthropic/");
        let system = self.system_prompt();
        let tools_def = tools::definitions();
        let ctx_len = self.context_len();
        let reserve = 8_000 + system.len() / 4 + if self.tools_enabled { 3_500 } else { 0 };
        let budget = (ctx_len * 85 / 100).saturating_sub(reserve).max(4_000);
        let msgs = fit_budget(&self.session.messages, budget);

        let mut out: Vec<Value> = Vec::with_capacity(msgs.len() + 1);
        if anthropic {
            out.push(json!({"role": "system", "content": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}]}));
        } else {
            out.push(json!({"role": "system", "content": system}));
        }
        let last = msgs.len().saturating_sub(1);
        for (i, m) in msgs.iter().enumerate() {
            let mut v = json!({"role": m.role, "content": m.content});
            if anthropic && i == last && (m.role == "user" || m.role == "tool") {
                v["content"] = json!([{"type": "text", "text": m.content, "cache_control": {"type": "ephemeral"}}]);
            }
            if let Some(tc) = &m.tool_calls {
                if self.tools_enabled {
                    v["tool_calls"] = serde_json::to_value(tc).unwrap();
                } else {
                    // tool-less fallback: flatten calls into text
                    let names: Vec<&str> = tc.iter().map(|t| t.function.name.as_str()).collect();
                    v["content"] = json!(format!("{}\n[called tools: {}]", m.content, names.join(", ")));
                }
            }
            if m.role == "tool" {
                if self.tools_enabled {
                    v["tool_call_id"] = json!(m.tool_call_id);
                } else {
                    v["role"] = json!("user");
                    v["content"] = json!(format!("[tool result]\n{}", m.content));
                }
            }
            if !m.reasoning_details.is_empty() {
                v["reasoning_details"] = json!(m.reasoning_details);
            }
            out.push(v);
        }
        let mut body = json!({
            "model": model,
            "messages": out,
            "stream": true,
            "usage": {"include": true},
        });
        if self.tools_enabled {
            body["tools"] = tools_def;
            body["tool_choice"] = json!("auto");
        }
        if let Some(effort) = &self.cfg.reasoning_effort {
            body["reasoning"] = json!({"effort": effort});
        }
        if let Some(t) = self.cfg.temperature {
            body["temperature"] = json!(t);
        }
        body
    }

    /// Replace older messages with a dense summary.
    pub async fn compact(&mut self, focus: Option<&str>) -> Result<(usize, usize), String> {
        if self.session.messages.len() < 2 {
            return Err("niente da compattare".into());
        }
        let before = self.session.est_tokens();
        spinner::start("Compatto la conversazione");
        let mut transcript = String::new();
        if let Some(s) = &self.session.summary {
            transcript.push_str(&format!("PREVIOUS SUMMARY:\n{s}\n\n"));
        }
        for m in &self.session.messages {
            match m.role.as_str() {
                "user" => transcript.push_str(&format!("USER: {}\n\n", strip_context(&m.content))),
                "assistant" => {
                    if !m.content.trim().is_empty() {
                        transcript.push_str(&format!("ASSISTANT: {}\n\n", m.content));
                    }
                    for c in m.tool_calls.iter().flatten() {
                        transcript.push_str(&format!(
                            "ASSISTANT called {}({})\n",
                            c.function.name,
                            theme::truncate(&c.function.arguments, 400)
                        ));
                    }
                }
                _ => {
                    transcript.push_str(&format!("RESULT ({}): {}\n\n", m.name.as_deref().unwrap_or("tool"), tools::clip(&m.content, 1500)))
                }
            }
        }
        let max_chars = self.context_len() * 3;
        if transcript.len() > max_chars {
            let cut = transcript.len() - max_chars;
            let cut = (cut..transcript.len()).find(|i| transcript.is_char_boundary(*i)).unwrap_or(cut);
            transcript = format!("[...earliest part omitted...]\n{}", &transcript[cut..]);
        }
        let mut instructions = String::from(
            "You compress a terminal coding-assistant session so it can continue seamlessly in a fresh context. Write a dense summary in the user's language with these sections: Goal, Key facts & decisions, Files touched (path → current state), Commands run and outcomes, Open problems / next steps. Keep exact paths, identifiers, versions and error messages. No preamble.",
        );
        if let Some(f) = focus {
            instructions.push_str(&format!("\nFocus especially on: {f}"));
        }
        let model = self.cfg.small_model.clone().unwrap_or_else(|| self.cfg.model.clone());
        let res = self.client.complete(&model, &instructions, &transcript).await;
        spinner::stop();
        let (summary, usage) = res.map_err(|e| e.to_string())?;
        if summary.trim().is_empty() {
            return Err("riassunto vuoto".into());
        }
        self.record_usage(&usage, &model);
        self.session.summary = Some(summary.trim().to_string());
        self.session.messages.clear();
        self.session.context_tokens = 0;
        self.save();
        Ok((before, self.session.est_tokens()))
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum ToolsOutcome {
    Continue,
    Feedback,
    Stop,
    Interrupted,
}

enum Approval {
    Yes,
    Always(permissions::Rule),
    Feedback(String),
    No,
    Unavailable,
    Interrupt,
}

fn strip_context(s: &str) -> &str {
    match s.find("</context>") {
        Some(i) => s[i + "</context>".len()..].trim_start(),
        None => s,
    }
}

/// Fit the conversation in `budget` tokens: first shrink old tool output,
/// then drop the oldest whole turns. Never mutates the stored session.
pub fn fit_budget(messages: &[Message], budget: usize) -> Vec<Message> {
    let est = |m: &[Message]| m.iter().map(|x| x.est_tokens()).sum::<usize>();
    let mut msgs = messages.to_vec();
    if est(&msgs) <= budget {
        return msgs;
    }
    let keep_recent = 10.min(msgs.len());
    let cutoff = msgs.len() - keep_recent;
    for m in msgs.iter_mut().take(cutoff) {
        if m.role == "tool" && m.content.len() > 800 {
            m.content = format!("{}\n[... old tool output truncated to save context ...]", &m.content[..tools_floor(&m.content, 600)]);
        }
        if m.role == "user" && m.content.contains("<attachments>") && m.content.len() > 2000 {
            let s = strip_context(&m.content);
            m.content = format!("[old attachments removed]\n{}", theme::truncate(s.rsplit("</attachments>").next().unwrap_or(s), 1500));
        }
    }
    while est(&msgs) > budget {
        // drop everything up to the second user message
        let Some(next_user) = msgs.iter().enumerate().skip(1).find(|(_, m)| m.role == "user").map(|(i, _)| i) else { break };
        msgs.drain(..next_user);
    }
    if msgs.len() < messages.len() && !msgs.is_empty() {
        let note = "[Earlier messages were omitted to fit the context window.]\n\n";
        msgs[0].content = format!("{note}{}", msgs[0].content);
    }
    msgs
}

fn tools_floor(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Scrub a tool result before it reaches the model; the UI summary says how
/// many secrets were hidden.
fn sealed(out: &tools::Output) -> (String, String) {
    let (content, n) = crate::privacy::scrub(&out.content);
    let n = n + out.redacted;
    let summary = if n > 0 { format!("{} · 🔒 {}", out.summary, hidden_label(n)) } else { out.summary.clone() };
    (content, summary)
}

fn hidden_label(n: usize) -> String {
    if n == 1 {
        "1 segreto oscurato".into()
    } else {
        format!("{n} segreti oscurati")
    }
}

/// Inline `@path` mentions and piped stdin as attachments.
pub fn attachments(input: &str, stdin: Option<&str>, cwd: &Path) -> String {
    let mut out = String::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for word in input.split_whitespace() {
        let Some(raw) = word.strip_prefix('@') else { continue };
        let raw = raw.trim_end_matches([',', '.', ';', ':', '?', '!', ')', '"', '\'']);
        if raw.is_empty() {
            continue;
        }
        let p = tools::resolve(cwd, raw);
        if seen.contains(&p) || !p.exists() {
            continue;
        }
        seen.push(p.clone());
        let shown = tools::display_path(cwd, &p);
        if p.is_dir() {
            out.push_str(&format!("<directory path=\"{shown}\">\n{}</directory>\n", context::tree(&p, 2, 150)));
            continue;
        }
        match std::fs::read(&p) {
            Ok(b) if b.iter().take(8192).any(|x| *x == 0) => {
                out.push_str(&format!("<file path=\"{shown}\">(binary, {} bytes)</file>\n", b.len()))
            }
            Ok(b) => {
                let s = String::from_utf8_lossy(&b);
                let is_env = p.file_name().and_then(|n| n.to_str()).is_some_and(crate::privacy::is_env_file);
                let s = if is_env { crate::privacy::redact_env_file(&s).0.into() } else { s };
                out.push_str(&format!("<file path=\"{shown}\">\n{}\n</file>\n", tools::clip(&s, 60_000)));
            }
            Err(e) => out.push_str(&format!("<file path=\"{shown}\">(unreadable: {e})</file>\n")),
        }
    }
    if let Some(s) = stdin {
        if !s.trim().is_empty() {
            out.push_str(&format!("<stdin>\n{}\n</stdin>\n", tools::clip(s.trim_end(), 100_000)));
        }
    }
    if out.is_empty() {
        out
    } else {
        format!("<attachments>\n{out}</attachments>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_drops_oldest_turns_and_keeps_pairs() {
        let mut msgs = vec![];
        for i in 0..20 {
            msgs.push(Message::user(format!("question {i} {}", "x".repeat(4000))));
            msgs.push(Message::assistant(format!("answer {i}")));
        }
        let fitted = fit_budget(&msgs, 5_000);
        assert!(fitted.iter().map(|m| m.est_tokens()).sum::<usize>() <= 5_000);
        assert_eq!(fitted[0].role, "user");
        assert!(fitted[0].content.contains("omitted"));
        assert!(fitted.last().unwrap().content.contains("answer 19"));
    }

    #[test]
    fn attachments_include_mentions_and_stdin() {
        let dir = std::env::temp_dir().join(format!("gianni-att-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), "hello notes").unwrap();
        let a = attachments("look at @notes.txt, please", Some("piped data"), &dir);
        assert!(a.contains("<file path=\"notes.txt\">") && a.contains("hello notes"));
        assert!(a.contains("<stdin>\npiped data"));
        assert_eq!(attachments("email me @ home", None, &dir), "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
