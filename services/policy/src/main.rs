//! tz-policy 服务入口占位（策略库与管理测试已在 lib 中完成，下发接口后续接入）。

fn main() {
    let store = tz_policy::PolicyStore::new();
    println!(
        "{}: 当前策略版本 {}（{} 条规则），下发接口待接入",
        tz_policy::SERVICE_NAME,
        store.current().version,
        tz_guard::PolicyEngine::new().map(|engine| engine.policy_count()).unwrap_or(0)
    );
}
