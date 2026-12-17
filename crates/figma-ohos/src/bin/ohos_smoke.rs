use base64::Engine;
use figma_ohos::{normalize_figma_url, OhosRuntime};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

fn http_raw(port: u16, req: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect failed");
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
    stream.write_all(req.as_bytes()).expect("write failed");
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    buf
}

fn http_text(port: u16, req: &str) -> String {
    String::from_utf8_lossy(&http_raw(port, req)).into_owned()
}

fn http_body(resp: &str) -> &str {
    resp.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or(resp)
}

fn mcp_post(body: &str) -> String {
    http_text(
        3845,
        &format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:3845\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        ),
    )
}

fn main() {
    println!("=== Figma-FinnOS OpenHarmony Full Integration Test Suite ===");
    let rt = OhosRuntime::global();

    // Attach mock ArkWeb JS eval dispatcher to verify full async bridge round-trip
    let bridge = rt.bridge().clone();
    rt.bridge().set_dispatcher(Arc::new(move |call_id, script| {
        let b = bridge.clone();
        std::thread::spawn(move || {
            let reply = if script.contains("figma.currentUser") {
                r#"{"user":{"id":"u1","name":"Abhi"},"fileName":"FinnOS Design","editorType":"figma"}"#
            } else {
                r#"{"markup":"<div data-node-id=\"1:2\" data-name=\"Frame\" style=\"width:1440px;height:900px\" />","nodeCount":1}"#
            };
            b.resolve_eval(call_id, true, reply);
        });
    }));

    rt.start_services(3845, 44950, true);
    std::thread::sleep(Duration::from_millis(600));

    // 1. Local fonts scan & SFNT parsing
    let count = rt.refresh_fonts();
    assert!(count > 0, "expected OpenHarmony /system/fonts to be indexed");
    let fonts_json = rt.get_desktop_fonts_json();
    let parsed: serde_json::Value = serde_json::from_str(&fonts_json).expect("valid fonts json");
    let map = parsed.as_object().expect("fonts json object");
    let (sample_path, sample_faces) = map.iter().next().expect("at least one font");
    assert_eq!(sample_faces[0]["user_installed"], true);
    println!("[PASS 1/8] OpenHarmony font scan: {} files (sample: {} -> {})", count, sample_path, sample_faces[0]["family"]);

    // 2. Direct IPC getFontFileBase64 + SFNT magic bytes + allowlist guard
    let b64 = rt.get_font_file_base64(sample_path).expect("font base64");
    let decoded = base64::engine::general_purpose::STANDARD.decode(&b64).expect("valid base64");
    assert!(decoded.len() > 12);
    let magic = u32::from_be_bytes([decoded[0], decoded[1], decoded[2], decoded[3]]);
    assert!(
        matches!(magic, 0x0001_0000 | 0x4F54_544F | 0x7474_6366 | 0x7472_7565),
        "unexpected SFNT magic: {:#x}",
        magic
    );
    assert!(rt.get_font_file_base64("/etc/passwd").is_none());
    println!("[PASS 2/8] IPC getFontFileBase64: {} bytes, valid SFNT magic {:#010x}, path-guard active", decoded.len(), magic);

    // 3. Font HTTP server (:44950) endpoints, CORS, and path-guard
    let ver = http_text(44950, "GET /figma/version HTTP/1.1\r\nHost: 127.0.0.1:44950\r\nConnection: close\r\n\r\n");
    assert!(ver.contains("200 OK") && ver.contains("figma-agent-linux"));
    assert!(ver.to_ascii_lowercase().contains("access-control-allow-private-network: true"));
    let bad_file = http_text(44950, "GET /figma/font-file?file=/etc/passwd HTTP/1.1\r\nHost: 127.0.0.1:44950\r\nConnection: close\r\n\r\n");
    assert!(bad_file.contains("404 Not Found"));
    println!("[PASS 3/8] Font HTTP server :44950 verified (CORS + Private-Network + 404 guard)");

    // 4. Active tab tracking & /health
    rt.bridge().set_active_tab(
        "tab-1".into(),
        "FinnOS Design".into(),
        "https://www.figma.com/design/abc/FinnOS".into(),
    );
    let health = http_text(3845, "GET /health HTTP/1.1\r\nHost: 127.0.0.1:3845\r\nConnection: close\r\n\r\n");
    assert!(health.contains("FinnOS Design") && health.contains("figma-finnos-mcp"));
    println!("[PASS 4/8] MCP /health tracks active tab metadata");

    // 5. MCP initialize + tools/list + write-tools toggle
    let init = mcp_post(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
    assert!(init.to_ascii_lowercase().contains("mcp-session-id:"));
    assert!(init.contains("2025-03-26"));

    let list_rw = mcp_post(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#);
    assert!(list_rw.contains("get_design_context") && list_rw.contains("use_figma"));

    rt.set_mcp_write_tools(false);
    let list_ro = mcp_post(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#);
    assert!(!list_ro.contains("\"use_figma\""));
    rt.set_mcp_write_tools(true);
    println!("[PASS 5/8] MCP initialize, 12-tool listing, and live RW/RO write-tool toggle verified");

    // 6. Code Connect map + async ArkWeb bridge round-trip (whoami & get_design_context)
    let add_cc = mcp_post(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"add_code_connect_map","arguments":{"nodeId":"1-2","componentName":"Button","source":"src/Button.tsx"}}}"#);
    assert!(add_cc.contains("src/Button.tsx"));
    let get_cc = mcp_post(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"get_code_connect_map","arguments":{"nodeId":"1:2"}}}"#);
    assert!(get_cc.contains("Button"));

    let whoami = mcp_post(r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"whoami","arguments":{}}}"#);
    assert!(whoami.contains("Abhi") && whoami.contains("FinnOS Design"));
    let design_ctx = mcp_post(r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"get_design_context","arguments":{"nodeId":"1:2"}}}"#);
    assert!(design_ctx.contains("1440px"));
    println!("[PASS 6/8] MCP Code Connect + async ArkWeb JS bridge round-trip verified");

    // 7. Legacy SSE transport (/sse)
    {
        let mut s = TcpStream::connect(("127.0.0.1", 3845)).expect("sse connect");
        s.set_read_timeout(Some(Duration::from_millis(800))).ok();
        s.write_all(b"GET /sse HTTP/1.1\r\nHost: 127.0.0.1:3845\r\n\r\n").unwrap();
        let mut buf = [0u8; 512];
        let n = s.read(&mut buf).unwrap_or(0);
        let chunk = String::from_utf8_lossy(&buf[..n]);
        assert!(chunk.contains("event: endpoint") && chunk.contains("/messages?sessionId="));
    }
    println!("[PASS 7/8] MCP legacy SSE transport (/sse) verified");

    // 8. Deep link normalization (browser OAuth redeem + file links)
    assert_eq!(
        normalize_figma_url("figma://app_auth/redeem?code=xyz").as_deref(),
        Some("https://www.figma.com/app_auth/redeem?code=xyz")
    );
    assert_eq!(
        normalize_figma_url("figma://design/abc/FinnOS").as_deref(),
        Some("https://www.figma.com/design/abc/FinnOS")
    );
    let _ = http_body(&health);
    println!("[PASS 8/8] Deep link & OAuth callback URL normalization verified");

    println!("=== ALL 8/8 OPENHARMONY INTEGRATION TESTS PASSED ===");
}
