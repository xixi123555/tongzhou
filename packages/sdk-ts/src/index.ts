// remoteFuture TypeScript SDK 入口：协议类型来自 proto 生成代码，P3-6 起补充客户端与重试逻辑。
export * as common from './gen/tz/common/v1/common';
export * as action from './gen/tz/action/v1/action';
export * as observation from './gen/tz/action/v1/observation';
export * as session from './gen/tz/session/v1/session';
export * as events from './gen/tz/event/v1/events';
export * as audit from './gen/tz/audit/v1/audit';
export * as task from './gen/tz/task/v1/task';
export * as gateway from './gen/tz/gateway/v1/action_service';
export * as input from './gen/tz/input/v1/input';
export * as transportData from './gen/tz/transport/v1/data';
export * as signaling from './gen/tz/transport/v1/signaling';
export { GatewayClient, GatewayError } from './client';
export type { GatewayClientOptions } from './client';
