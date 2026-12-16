# 可观测性基线（P0-5）

## 组成

- Rust 侧统一入口：`crates/tz-telemetry`。`init_telemetry(service_name)` 初始化 OTLP/HTTP trace + metrics 导出、JSON 日志与 `tracing-opentelemetry` 桥接；所有服务骨架与 `tz-host` 启动时调用。
- 本地栈：`deploy/docker-compose.dev.yml` 中的 OTel Collector（`:4317` gRPC、`:4318` HTTP、`:13133` 健康检查）把 trace 转发到 Tempo（Grafana 数据源 `tempo`），把 metrics 以 Prometheus 格式暴露在 `:8889` 供 Prometheus 抓取，再接入 Grafana 数据源 `prometheus`。
- Grafana 预置仪表盘：`deploy/grafana/dashboards/tz-overview.json`（uid `tz-overview`），包含活跃会话数、新建会话速率、帧率、码率、连接耗时 p50/p95、端到端延迟 p50/p95、动作耗时 p95、动作成功率。

指标名（OTel 点号命名，Prometheus 下划线导出）：

| 指标 | 类型 | 含义 |
|---|---|---|
| `tz.sessions.active` | gauge | 活跃会话数 |
| `tz.sessions.started` | counter | 会话创建总数（`mode` 标签） |
| `tz.connect.duration` | histogram | 点击连接到出画面耗时 ms（`path` 标签） |
| `tz.latency.end_to_end` | histogram | 端到端画面延迟 ms（`profile` 标签） |
| `tz.video.fps` | gauge | 视频帧率 |
| `tz.video.bitrate` | gauge | 视频码率 kbps |
| `tz.action.duration` | histogram | 动作耗时 ms（`kind` 标签） |
| `tz.actions` | counter | 动作总数（`kind`、`status` 标签） |

## 验证方法

```bash
make dev
node scripts/simulate-trace.mjs                 # 三端模拟 trace，并在 Tempo 与 Grafana 数据源代理里回查
cargo run -p tz-telemetry --example emit_trace  # Rust 侧真实 OTel 导出 + 指标
```

- Grafana：http://127.0.0.1:3000（admin / tzdev），仪表盘 `remoteFuture 总览`，Explore 选择 Tempo 数据源按 trace_id 或 TraceQL 查询。
- Prometheus：http://127.0.0.1:9090，`__name__` 含 `tz_*` 指标。
- 2026-12-16 实测：模拟 trace 在 Tempo 与 Grafana Tempo 数据源代理中均可看到 `tz-client → tz-gateway → tz-host` 三个服务；Rust 示例导出的 trace 根服务为 `tz-simulator-rust`；Prometheus 已采集 `tz_sessions_active`、`tz_connect_duration_*` 等全部指标，Grafana 仪表盘已加载。
