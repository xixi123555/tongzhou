//! P7-1 服务 API 集成测试：经 gRPC 验证创建、读取、列表、更新（版本+1 回 Draft）、发布、
//! 检索、停用与删除的错误码与行为。

use tz_playbook::{grpc_service, PlaybookBackend};
use tz_types::tz::playbook::v1 as pb;
use tz_types::tz::playbook::v1::playbook_service_client::PlaybookServiceClient;

fn step(description: &str) -> pb::PlaybookStep {
    pb::PlaybookStep {
        description: description.into(),
        action: Some(pb::ActionTemplate {
            action_kind: "click".into(),
            params: [("target".to_string(), "确定".to_string())].into_iter().collect(),
            target: "role:button;name:确定".into(),
        }),
        expect: Some(pb::ExpectTemplate { condition: "text_visible".into(), timeout_ms: 1500 }),
    }
}

fn draft(name: &str, symptom: &str) -> pb::PlaybookDraft {
    pb::PlaybookDraft {
        name: name.into(),
        description: "gRPC 服务测试".into(),
        applicable_os: vec!["macos".into()],
        applicable_apps: Vec::new(),
        symptoms: vec![symptom.into()],
        visibility: Some(pb::Visibility {
            scope: Some(pb::visibility::Scope::Organization(pb::OrganizationVisibility {
                org_id: "org-api-test".into(),
            })),
        }),
        steps: vec![step("打开设置"), step("执行修复")],
        rollback_steps: vec![step("回滚设置")],
        success_checks: vec!["问题已恢复".into()],
    }
}

#[tokio::test]
async fn grpc_playbook_crud_publish_search_and_errors() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
    let address = listener.local_addr().expect("缺少地址");
    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
    tokio::spawn(async move {
        let _ = tonic::transport::Server::builder()
            .add_service(grpc_service(PlaybookBackend::memory()))
            .serve_with_incoming(incoming)
            .await;
    });
    let mut client = PlaybookServiceClient::connect(format!("http://{address}")).await.expect("连接失败");

    let created = client
        .create_playbook(pb::CreatePlaybookRequest {
            playbook_id: "pb-api-1".into(),
            draft: Some(draft("打印机脱机修复", "打印机脱机无法打印")),
        })
        .await
        .expect("创建失败")
        .into_inner()
        .playbook
        .expect("缺少 playbook");
    assert_eq!(created.version, 1);
    assert_eq!(created.status, pb::PlaybookStatus::Draft as i32);

    let duplicate = client
        .create_playbook(pb::CreatePlaybookRequest {
            playbook_id: "pb-api-1".into(),
            draft: Some(draft("重复", "重复")),
        })
        .await
        .expect_err("重复 ID 应失败");
    assert_eq!(duplicate.code(), tonic::Code::AlreadyExists);

    let fetched = client
        .get_playbook(pb::GetPlaybookRequest { playbook_id: "pb-api-1".into() })
        .await
        .expect("读取失败")
        .into_inner()
        .playbook
        .expect("缺少 playbook");
    assert_eq!(fetched.name, "打印机脱机修复");
    assert_eq!(
        client
            .list_playbooks(pb::ListPlaybooksRequest {})
            .await
            .expect("列表失败")
            .into_inner()
            .playbooks
            .len(),
        1
    );

    let missing = client
        .get_playbook(pb::GetPlaybookRequest { playbook_id: "missing".into() })
        .await
        .expect_err("不存在应失败");
    assert_eq!(missing.code(), tonic::Code::NotFound);

    let context = pb::SearchPlaybooksRequest {
        query: "打印机脱机".into(),
        user_id: "user-api".into(),
        org_id: "org-api-test".into(),
        top_k: 3,
    };
    assert!(
        client.search_playbooks(context.clone()).await.expect("检索失败").into_inner().hits.is_empty(),
        "Draft 不应被检索"
    );
    let published = client
        .publish_playbook(pb::PublishPlaybookRequest { playbook_id: "pb-api-1".into() })
        .await
        .expect("发布失败")
        .into_inner()
        .playbook
        .expect("缺少 playbook");
    assert_eq!(published.status, pb::PlaybookStatus::Published as i32);
    let hits = client.search_playbooks(context).await.expect("检索失败").into_inner().hits;
    assert_eq!(hits[0].playbook_id, "pb-api-1");
    assert!(hits[0].score > 0.2);

    let updated = client
        .update_playbook(pb::UpdatePlaybookRequest {
            playbook_id: "pb-api-1".into(),
            draft: Some(draft("打印机脱机修复 v2", "打印机离线")),
        })
        .await
        .expect("更新失败")
        .into_inner()
        .playbook
        .expect("缺少 playbook");
    assert_eq!(updated.version, 2);
    assert_eq!(updated.status, pb::PlaybookStatus::Draft as i32);
    let disabled = client
        .disable_playbook(pb::DisablePlaybookRequest { playbook_id: "pb-api-1".into() })
        .await
        .expect("停用失败")
        .into_inner()
        .playbook
        .expect("缺少 playbook");
    assert_eq!(disabled.status, pb::PlaybookStatus::Disabled as i32);
    let deleted = client
        .delete_playbook(pb::DeletePlaybookRequest { playbook_id: "pb-api-1".into() })
        .await
        .expect("删除失败")
        .into_inner();
    assert!(deleted.deleted);
    assert_eq!(deleted.playbook_id, "pb-api-1");
}
