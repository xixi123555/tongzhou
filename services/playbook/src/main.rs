//! tz-playbook 服务入口（P7-1）：gRPC Playbook CRUD/发布/检索；配置数据库时使用 Postgres+pgvector，
//! 否则使用进程内存储。

use tz_types::tz::playbook::v1::playbook_service_server::PlaybookServiceServer;

#[tokio::main]
async fn main() {
    let service = tz_playbook::SERVICE_NAME;
    let telemetry = match tz_telemetry::init_telemetry(service) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("telemetry 初始化失败: {error}");
            None
        }
    };
    let address = std::env::var("TZ_PLAYBOOK_GRPC_ADDR").unwrap_or_else(|_| "127.0.0.1:7020".into());
    let backend =
        match std::env::var("TZ_PLAYBOOK_DATABASE_URL").or_else(|_| std::env::var("TZ_DATABASE_URL")) {
            Ok(url) if !url.trim().is_empty() => {
                let mut store = match tz_playbook::PostgresPlaybookStore::connect(&url) {
                    Ok(store) => store,
                    Err(error) => {
                        eprintln!("Postgres 连接失败: {error}");
                        std::process::exit(1);
                    }
                };
                if let Err(error) = store.migrate() {
                    eprintln!("Playbook 迁移失败: {error}");
                    std::process::exit(1);
                }
                tracing::info!(%url, "Playbook 使用 Postgres + pgvector 存储");
                tz_playbook::PlaybookBackend::postgres(store)
            }
            _ => {
                tracing::info!("Playbook 使用进程内存储（未配置 TZ_PLAYBOOK_DATABASE_URL）");
                tz_playbook::PlaybookBackend::memory()
            }
        };
    let service_server: PlaybookServiceServer<_> = tz_playbook::grpc_service(backend);
    println!("{service}: gRPC PlaybookService 监听 {address}");
    if let Err(error) = tonic::transport::Server::builder()
        .add_service(service_server)
        .serve(address.parse().expect("TZ_PLAYBOOK_GRPC_ADDR 必须是 SocketAddr"))
        .await
    {
        eprintln!("gRPC 服务退出: {error}");
    }
    if let Some(guard) = telemetry {
        let _ = guard.shutdown();
    }
}
