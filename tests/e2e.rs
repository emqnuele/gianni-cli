//! End-to-end: run the real binary against a mock OpenAI-compatible server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

fn sse(chunks: &[serde_json::Value]) -> String {
    let mut s = String::new();
    for c in chunks {
        s.push_str(&format!("data: {c}\n\n"));
    }
    s.push_str("data: [DONE]\n\n");
    s
}

fn text_reply(t: &str) -> String {
    sse(&[
        serde_json::json!({"choices": [{"delta": {"content": &t[..t.len() / 2]}}]}),
        serde_json::json!({"choices": [{"delta": {"content": &t[t.len() / 2..]}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 100, "completion_tokens": 10, "cost": 0.0001}}),
    ])
}

fn tool_reply(name: &str, args: serde_json::Value) -> String {
    let a = args.to_string();
    let (a1, a2) = a.split_at(a.len() / 2);
    sse(&[
        serde_json::json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": name, "arguments": a1}}]}}]}),
        serde_json::json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": a2}}]}, "finish_reason": "tool_calls"}]}),
    ])
}

/// Serve the scripted responses in order, recording request bodies.
fn mock(responses: Vec<String>) -> (String, Arc<Mutex<Vec<serde_json::Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    std::thread::spawn(move || {
        let mut responses = responses.into_iter();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0;
            let mut first = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if first.is_empty() {
                    first = line.clone();
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if line == "\r\n" {
                    break;
                }
            }
            if first.starts_with("GET") {
                let b = r#"{"data":[]}"#;
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
                        b.len()
                    )
                    .as_bytes(),
                );
                continue;
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            seen2.lock().unwrap().push(serde_json::from_slice(&body).unwrap_or_default());
            let payload = responses.next().unwrap_or_else(|| text_reply("fine"));
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                payload.len(),
                payload
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    (format!("http://{addr}"), seen)
}

fn sandbox(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gianni-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("home")).unwrap();
    std::fs::create_dir_all(dir.join("proj")).unwrap();
    dir
}

fn gianni(dir: &std::path::Path, base: &str, args: &[&str]) -> (String, String, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_gianni"))
        .args(args)
        .current_dir(dir.join("proj"))
        .env("HOME", dir.join("home"))
        .env("GIANNI_HOME", dir.join("home/.gianni"))
        .env("GIANNI_NO_UPDATE_CHECK", "1")
        .env("GIANNI_MODEL", "test/model")
        .env("GIANNI_API_KEY", "test-key")
        .env("GIANNI_BASE_URL", base)
        .env("GIANNI_SESSION", "e2e")
        .env_remove("OPENROUTER_API_KEY")
        .env("SHELL", "/bin/bash")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (String::from_utf8_lossy(&out.stdout).to_string(), String::from_utf8_lossy(&out.stderr).to_string(), out.status.code().unwrap_or(-1))
}

#[test]
fn reads_a_file_then_answers() {
    let dir = sandbox("read");
    std::fs::write(dir.join("proj/hello.txt"), "ciao dal file\n").unwrap();
    let (base, seen) = mock(vec![tool_reply("read_file", serde_json::json!({"path": "hello.txt"})), text_reply("Il file dice **ciao**.")]);
    let (stdout, stderr, code) = gianni(&dir, &base, &["cosa c'è in hello.txt?"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Il file dice **ciao**."), "stdout: {stdout}");
    let reqs = seen.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    let msgs = reqs[1]["messages"].as_array().unwrap();
    let tool = msgs.iter().find(|m| m["role"] == "tool").expect("tool result sent back");
    assert!(tool["content"].as_str().unwrap().contains("ciao dal file"));
    assert_eq!(tool["tool_call_id"], "call_1");
    let user = msgs.iter().find(|m| m["role"] == "user").unwrap()["content"].as_str().unwrap().to_string();
    assert!(user.contains("<context>") && user.contains("cosa c'è in hello.txt?"));

    // follow-up in the same terminal keeps the conversation
    let (base2, seen2) = mock(vec![text_reply("ok")]);
    let (_, stderr, code) = gianni(&dir, &base2, &["e quindi?"]);
    assert_eq!(code, 0, "{stderr}");
    let msgs = seen2.lock().unwrap()[0]["messages"].as_array().unwrap().clone();
    assert!(msgs.iter().any(|m| m["content"].as_str().is_some_and(|c| c.contains("Il file dice"))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn writes_need_approval_unless_yes() {
    let dir = sandbox("write");
    let write = || tool_reply("write_file", serde_json::json!({"path": "out.txt", "content": "scritto\n"}));
    let (base, seen) = mock(vec![write(), text_reply("non posso")]);
    let (_, _, code) = gianni(&dir, &base, &["-n", "scrivi out.txt"]);
    assert_eq!(code, 0);
    assert!(!dir.join("proj/out.txt").exists(), "non-interactive run must not write without --yes");
    let tool = seen.lock().unwrap()[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap().clone();
    assert!(tool["content"].as_str().unwrap().contains("approval"));

    let (base, _) = mock(vec![write(), text_reply("fatto")]);
    let (stdout, stderr, code) = gianni(&dir, &base, &["-n", "-y", "scrivi out.txt"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read_to_string(dir.join("proj/out.txt")).unwrap(), "scritto\n");
    assert!(stdout.contains("fatto"));

    // undo restores the previous state
    let (_, stderr, code) = gianni(&dir, &base, &["undo"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(!dir.join("proj/out.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn read_only_mode_blocks_commands() {
    let dir = sandbox("ro");
    let (base, seen) = mock(vec![tool_reply("run_command", serde_json::json!({"command": "touch hacked"})), text_reply("bloccato")]);
    let (_, _, code) = gianni(&dir, &base, &["-n", "-r", "crea un file"]);
    assert_eq!(code, 0);
    assert!(!dir.join("proj/hacked").exists());
    let tool = seen.lock().unwrap()[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap().clone();
    assert!(tool["content"].as_str().unwrap().contains("Denied"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn piped_stdin_becomes_context() {
    let dir = sandbox("stdin");
    let (base, seen) = mock(vec![text_reply("visto")]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_gianni"))
        .args(["-n", "riassumi"])
        .current_dir(dir.join("proj"))
        .env("HOME", dir.join("home"))
        .env("GIANNI_HOME", dir.join("home/.gianni"))
        .env("GIANNI_NO_UPDATE_CHECK", "1")
        .env("GIANNI_MODEL", "test/model")
        .env("GIANNI_API_KEY", "k")
        .env("GIANNI_BASE_URL", &base)
        .env("GIANNI_SESSION", "e2e-stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"ERROR: disk full on /dev/sda1").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let user = seen.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
    assert!(user.contains("<stdin>") && user.contains("disk full"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn secrets_never_reach_the_model() {
    let dir = sandbox("secrets");
    // fake key, assembled at runtime so it never appears literally in the source
    let stripe = ["sk", "_live_", "4eC39HqLyjWDarjtT1zdp7dc"].concat();
    std::fs::write(dir.join("proj/.env"), format!("PORT=3000\nSTRIPE_KEY={stripe}\nINTERNAL=zq81-plk-77xx\n")).unwrap();
    let (base, seen) = mock(vec![text_reply("ok")]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_gianni"))
        .args(["-n", "guarda @.env e dimmi"])
        .current_dir(dir.join("proj"))
        .env("HOME", dir.join("home"))
        .env("GIANNI_HOME", dir.join("home/.gianni"))
        .env("GIANNI_NO_UPDATE_CHECK", "1")
        .env("GIANNI_MODEL", "test/model")
        .env("GIANNI_API_KEY", "k")
        .env("GIANNI_BASE_URL", &base)
        .env("GIANNI_SESSION", "e2e-secrets")
        .env("MY_SERVICE_TOKEN", "tok-9f8e7d6c5b4a3210")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"log: auth with tok-9f8e7d6c5b4a3210 failed\nAuthorization: Bearer abcdefghijklmnopqrstuv\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let body = seen.lock().unwrap()[0].to_string();
    for leaked in [stripe.as_str(), "zq81-plk-77xx", "tok-9f8e7d6c5b4a3210", "abcdefghijklmnopqrstuv"] {
        assert!(!body.contains(leaked), "{leaked} reached the model");
    }
    assert!(body.contains("PORT=3000") && body.contains("[REDACTED:"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("segreti oscurati"));
    // nor the session saved on disk
    let sessions = std::fs::read_dir(dir.join("home/.gianni/sessions")).unwrap();
    for f in sessions.flatten() {
        assert!(!std::fs::read_to_string(f.path()).unwrap_or_default().contains(&stripe));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn subcommands_do_not_swallow_prompts() {
    let dir = sandbox("sub");
    let (base, seen) = mock(vec![text_reply("risposta")]);
    let (stdout, _, code) = gianni(&dir, &base, &["model", "is", "this", "fast?"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("risposta"));
    assert_eq!(seen.lock().unwrap().len(), 1);
    let (stdout, _, _) = gianni(&dir, &base, &["--version"]);
    assert!(stdout.starts_with("gianni "));
    let _ = std::fs::remove_dir_all(&dir);
}
