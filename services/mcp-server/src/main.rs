//! tz-mcp-server 入口：stdio 或 HTTP 传输，后端通过 REST 网关执行工具。

use std::sync::Arc;

#[tokio::main]
async fn main() {
    let gateway_url = std::env::var("TZ_GATEWAY_URL").unwrap_or_else(|_| "http://127.0.0.1:7005".into());
    let gateway_token = std::env::var("TZ_GATEWAY_TOKEN").unwrap_or_else(|_| "tz-dev-token".into());
    let backend = tz_mcp_server::GatewayHttpBackend::new(gateway_url, gateway_token.clone())
        .expect("创建网关 HTTP 客户端失败");
    let server = Arc::new(tz_mcp_server::McpServer::new(backend));
    let transport = std::env::var("TZ_MCP_TRANSPORT").unwrap_or_else(|_| "stdio".into());
    if transport == "http" {
        let addr = std::env::var("TZ_MCP_HTTP_ADDR").unwrap_or_else(|_| "127.0.0.1:7007".into());
        let token = std::env::var("TZ_MCP_TOKEN").unwrap_or(gateway_token);
        let listener = tokio::net::TcpListener::bind(&addr).await.expect("绑定 MCP HTTP 端口失败");
        eprintln!("tz-mcp-server HTTP 监听 http://{addr}/mcp");
        let router = tz_mcp_server::http_router(server, token);
        if let Err(error) = axum::serve(listener, router).await {
            eprintln!("MCP HTTP 服务退出: {error}");
        }
    } else if let Err(error) = tz_mcp_server::serve_stdio(server).await {
        eprintln!("MCP stdio 服务退出: {error}");
    }
}
