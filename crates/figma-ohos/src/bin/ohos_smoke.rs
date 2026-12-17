use figma_ohos::OhosRuntime;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn http_request(port: u16, req: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect failed");
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
    stream.write_all(req.as_bytes()).expect("write failed");
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

fn main() {
    println!("=== Figma-FinnOS OpenHarmony Live Smoke Test ===");
    let rt = OhosRuntime::global();
    rt.start_services(3845, 44950, true);
    std::thread::sleep(Duration::from_millis(600));

    let count = rt.refresh_fonts();
    println!("[1/4] Local fonts scanned on OpenHarmony: {} files", count);
    assert!(count > 0, "expected OpenHarmony /system/fonts to be indexed");

    let fonts_json = rt.get_desktop_fonts_json();
    let parsed: serde_json::Value = serde_json::from_str(&fonts_json).expect("valid json");
    let map = parsed.as_object().expect("json object");
    let (sample_path, sample_faces) = map.iter().next().expect("at least one font");
    println!(
        "[2/4] Sample parsed OpenHarmony font: {} -> {}",
        sample_path, sample_faces[0]["family"]
    );

    let b64 = rt
        .get_font_file_base64(sample_path)
        .expect("must read indexed OpenHarmony font");
    println!(
        "[3/4] Direct Rust IPC getFontFileBase64: {} base64 chars (allowlist blocks /etc/passwd: {})",
        b64.len(),
        rt.get_font_file_base64("/etc/passwd").is_none()
    );

    let font_ver = http_request(
        44950,
        "GET /figma/version HTTP/1.1\r\nHost: 127.0.0.1:44950\r\nConnection: close\r\n\r\n",
    );
    let mcp_health = http_request(
        3845,
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1:3845\r\nConnection: close\r\n\r\n",
    );
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
    let mcp_tools = http_request(
        3845,
        &format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:3845\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        ),
    );

    println!(
        "[4/4] HTTP Servers on OpenHarmony:\n  :44950/figma/version -> {}\n  :3845/health         -> {}\n  :3845/mcp tools/list -> {} bytes (has get_design_context: {}, has use_figma: {})",
        font_ver.lines().last().unwrap_or(""),
        mcp_health.lines().last().unwrap_or(""),
        mcp_tools.len(),
        mcp_tools.contains("get_design_context"),
        mcp_tools.contains("use_figma"),
    );

    assert!(font_ver.contains("figma-agent-linux"));
    assert!(mcp_health.contains("figma-finnos-mcp"));
    assert!(mcp_tools.contains("get_design_context"));
    assert!(mcp_tools.contains("use_figma"));
    println!("=== ALL OPENHARMONY LIVE CHECKS PASSED ===");
}
