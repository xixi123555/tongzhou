//! B1.2 第一阶段：150 个 ActRequest 在 REST 与 gRPC 两形态上逐条对比，结果必须完全一致。

use serde_json::Value;
use std::sync::Arc;
use tz_gateway::{grpc_service, http_router, ConformanceBackend, GatewayCore};
use tz_types::protojson::{json_to_message, message_to_json};
use tz_types::tz::action::v1::ActRequest;
use tz_types::tz::gateway::v1::action_service_client::ActionServiceClient;
use tz_types::tz::gateway::v1::ActResponse;

const TOKEN: &str = "tz-conformance-token";

fn requests() -> Vec<Value> {
    serde_json::from_str(include_str!("../../../proto/conformance/act_requests.json"))
        .expect("读取一致性用例失败")
}

#[tokio::test]
async fn rest_and_grpc_return_identical_act_results_for_150_cases() {
    let cases = requests();
    assert_eq!(cases.len(), 150);
    let core = Arc::new(GatewayCore::new(Box::new(ConformanceBackend::new()), vec![TOKEN.into()], 10_000.0));
    let http_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定 REST 失败");
    let http_addr = http_listener.local_addr().expect("缺少 REST 地址");
    tokio::spawn(async move {
        let _ = axum::serve(http_listener, http_router(core.clone())).await;
    });
    let grpc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定 gRPC 失败");
    let grpc_addr = grpc_listener.local_addr().expect("缺少 gRPC 地址");
    let incoming = tokio_stream::wrappers::TcpListenerStream::new(grpc_listener);
    let grpc_core =
        Arc::new(GatewayCore::new(Box::new(ConformanceBackend::new()), vec![TOKEN.into()], 10_000.0));
    tokio::spawn(async move {
        let _ = tonic::transport::Server::builder()
            .add_service(grpc_service(grpc_core))
            .serve_with_incoming(incoming)
            .await;
    });
    let http = reqwest::Client::new();
    let mut grpc = ActionServiceClient::connect(format!("http://{grpc_addr}")).await.expect("连接 gRPC 失败");
    let mut mismatches = 0usize;
    for (index, case) in cases.iter().enumerate() {
        let rest = http
            .post(format!("http://{http_addr}/v1/act"))
            .bearer_auth(TOKEN)
            .json(case)
            .send()
            .await
            .expect("REST 请求失败");
        assert_eq!(rest.status(), 200, "REST 第 {index} 条失败");
        let body: Value = rest.json().await.expect("REST 响应不是 JSON");
        let parsed: ActResponse =
            json_to_message("tz.gateway.v1.ActResponse", body).expect("解析 ActResponse 失败");
        let rest_result = parsed.result.expect("REST 缺少 result");

        let request: ActRequest =
            json_to_message("tz.action.v1.ActRequest", case.clone()).expect("解析 ActRequest 失败");
        let mut tonic_request = tonic::Request::new(request);
        tonic_request.metadata_mut().insert("authorization", format!("Bearer {TOKEN}").parse().unwrap());
        let grpc_response = grpc.act(tonic_request).await.expect("gRPC act 失败").into_inner();
        let grpc_result = grpc_response.result.expect("gRPC 缺少 result");
        let rest_json = message_to_json("tz.action.v1.ActResult", &rest_result).expect("REST 序列化失败");
        let grpc_json = message_to_json("tz.action.v1.ActResult", &grpc_result).expect("gRPC 序列化失败");
        if rest_json != grpc_json {
            mismatches += 1;
        }
    }
    assert_eq!(mismatches, 0, "REST/gRPC 结果不一致数量: {mismatches}");
}
