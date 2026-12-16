SHELL := /bin/bash
.DEFAULT_GOAL := help

COMPOSE := docker compose -f deploy/docker-compose.dev.yml

.PHONY: help deps dev down health lint test bench bench-tz acceptance proto test-e2e

help:
	@echo "remoteFuture 开发命令："
	@echo "  make dev        启动本地依赖（Postgres/Redis/NATS/MinIO/coturn/可观测性）并做健康检查"
	@echo "  make down       停止本地依赖"
	@echo "  make health     检查本地依赖健康状态"
	@echo "  make lint       Rust fmt/clippy + 前端 eslint/typecheck"
	@echo "  make test       Rust 与前端单元测试"
	@echo "  make proto      生成并校验协议代码"
	@echo "  make bench      运行 bench/ 下的量化指标脚本"
	@echo "  make bench-tz   校验 TZ-Bench 任务集并按需在 VM 池并行运行"
	@echo "  make acceptance 汇总指标生成 reports/acceptance.md"

deps:
	pnpm install --frozen-lockfile

dev:
	$(COMPOSE) up -d --wait --wait-timeout 120

down:
	$(COMPOSE) down

health:
	node scripts/health.mjs

lint:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings
	pnpm lint
	pnpm typecheck

test:
	cargo test --workspace
	pnpm test

proto:
	./node_modules/.bin/buf lint
	PATH="$(HOME)/.cargo/bin:$$PATH" ./node_modules/.bin/buf generate
	./node_modules/.bin/buf build -o crates/tz-types/src/descriptor.bin

bench:
	node bench/run.mjs

bench-tz:
	node bench/tz-bench/run.mjs

acceptance:
	node scripts/acceptance.mjs

test-e2e:
	cargo build -p tz-signaling -p tz-host
	pnpm --filter @remotefuture/web build
	pnpm --filter @remotefuture/e2e e2e

dev-signaling:
	cargo run -p tz-signaling

dev-host:
	TZ_CONFIG_DIR=/tmp/tz-host cargo run -p tz-host -- --synthetic --code abc234

dev-web:
	pnpm dev:web

conformance:
	PATH="$(HOME)/.cargo/bin:$$PATH" cargo build -p tz-gateway --bin tz-gateway-conformance
	node scripts/conformance.mjs
