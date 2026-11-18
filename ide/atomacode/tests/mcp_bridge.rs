//! The `atomacode --mcp-stdio` bridge as an agent runs it (ADR 0017). Offline it answers the
//! handshake itself; with a port and token it sends the token, then pumps both ways.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn bridge(env: &[(&str, String)], input: &str) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_atomacode"));
    c.arg("--mcp-stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .env_remove("ATOMACODE_MCP_PORT")
        .env_remove("ATOMACODE_MCP_TOKEN");
    for (k, v) in env {
        c.env(k, v);
    }
    let mut p = c.spawn().unwrap();
    p.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = p.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn offline_bridge_answers_the_handshake() {
    let out = bridge(
        &[],
        concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_diagnostics"}}"#,
            "\n"
        ),
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(
        lines[0].contains(r#""serverInfo""#) && lines[0].contains("atomacode"),
        "{out}"
    );
    assert!(lines[1].contains(r#""isError":true"#), "{out}");
    assert!(lines[1].contains("No Atoma Code window"), "{out}");
}

#[test]
fn bridge_sends_the_token_then_pumps_both_ways() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut read = BufReader::new(s.try_clone().unwrap());
        let (mut token, mut msg) = (String::new(), String::new());
        read.read_line(&mut token).unwrap();
        read.read_line(&mut msg).unwrap();
        let mut write = s;
        writeln!(
            write,
            r#"{{"token":"{}","got":{}}}"#,
            token.trim(),
            msg.trim()
        )
        .unwrap();
    });
    let out = bridge(
        &[
            ("ATOMACODE_MCP_PORT", port.to_string()),
            ("ATOMACODE_MCP_TOKEN", "secret-1".into()),
        ],
        "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\"}\n",
    );
    server.join().unwrap();
    assert!(out.contains(r#""token":"secret-1""#), "{out}");
    assert!(out.contains(r#""method":"ping""#), "{out}");
}
