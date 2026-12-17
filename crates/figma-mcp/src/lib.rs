pub mod bridge;
pub mod protocol;
pub mod scripts;
pub mod server;
pub mod tools;

#[cfg(test)]
mod tests {
    use crate::bridge::{FigmaBridge, TabInfo};
    use crate::server::{build_router, McpState};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::{json, Value};
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;

    struct MockBridge;

    impl FigmaBridge for MockBridge {
        fn eval_js(
            &self,
            _script: String,
            _timeout_ms: u64,
        ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + '_>> {
            Box::pin(async {
                Ok(json!({
                    "fileName": "Test File",
                    "user": { "id": "1", "name": "Abhi" }
                }))
            })
        }

        fn active_tab_info(&self) -> Pin<Box<dyn Future<Output = TabInfo> + Send + '_>> {
            Box::pin(async {
                TabInfo {
                    tab_id: "tab-1".into(),
                    title: "Test File".into(),
                    url: "https://www.figma.com/design/abc/Test".into(),
                }
            })
        }
    }

    #[tokio::test]
    async fn mcp_initialize_and_list_tools() {
        let state = McpState::new(Arc::new(MockBridge), 3845, true);
        let app = build_router(state);

        // Initialize
        let req = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .header("host", "127.0.0.1:3845")
            .body(Body::from(
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "initialize",
                    "params": {}
                })
                .to_string(),
            ))
            .unwrap();

        let resp = tower_service_oneshot(app.clone(), req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers().get("mcp-session-id").is_some());

        // List tools
        let req = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .header("host", "127.0.0.1:3845")
            .body(Body::from(
                json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/list",
                    "params": {}
                })
                .to_string(),
            ))
            .unwrap();

        let resp = tower_service_oneshot(app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        let tools = parsed["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "get_design_context"));
        assert!(tools.iter().any(|t| t["name"] == "use_figma"));
    }

    async fn tower_service_oneshot(
        app: axum::Router,
        req: Request<Body>,
    ) -> axum::response::Response {
        use axum::body::Body;
        use std::task::Poll;
        let mut svc = app.into_service::<Body>();
        std::future::poll_fn(|cx| {
            use tower_service::Service;
            match svc.poll_ready(cx) {
                Poll::Ready(Ok(())) => Poll::Ready(()),
                Poll::Ready(Err(e)) => match e {},
                Poll::Pending => Poll::Pending,
            }
        })
        .await;
        use tower_service::Service;
        svc.call(req).await.unwrap()
    }
}
