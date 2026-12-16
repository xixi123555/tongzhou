/**
 * 示例：用 TS SDK 填写网页表单（先 observe，再用元素引用点击/输入）。
 *
 * 运行前启动网关并准备带真实被控端后端的会话：
 *   TZ_GATEWAY_URL=http://127.0.0.1:7005 TZ_GATEWAY_TOKEN=tz-dev-token pnpm exec tsx examples/fill-form.ts
 */
import { GatewayClient } from '../packages/sdk-ts/src/index';
import {
  ActRequest,
  Action,
  Click,
  ElementQuery,
  ObserveRequest,
  Target,
  TypeText,
} from '../packages/sdk-ts/src/gen/tz/action/v1/action';

async function main(): Promise<void> {
  const baseUrl = process.env.TZ_GATEWAY_URL ?? 'http://127.0.0.1:7005';
  const token = process.env.TZ_GATEWAY_TOKEN ?? 'tz-dev-token';
  const sessionId = process.env.TZ_SESSION_ID ?? 's-1';
  const client = new GatewayClient({ baseUrl, token });

  const observation = await client.observe(ObserveRequest.fromPartial({ sessionId }));
  console.log(observation.compactText);

  const nameQuery = ElementQuery.fromPartial({ role: 'textbox', name: '姓名' });
  const nameResult = await client.act(
    ActRequest.fromPartial({
      sessionId,
      taskId: 'fill-form',
      step: 1,
      action: Action.fromPartial({
        click: Click.fromPartial({
          target: Target.fromPartial({ query: nameQuery, snapshotId: observation.snapshotId }),
          button: 'left',
          count: 1,
        }),
      }),
      intent: '点击姓名输入框',
    }),
  );
  if (!nameResult.observationDelta) {
    console.error('缺少执行后观测，停止填写');
    process.exitCode = 1;
    return;
  }
  const e2eResult = await client.act(
    ActRequest.fromPartial({
      sessionId,
      taskId: 'fill-form',
      step: 2,
      action: Action.fromPartial({
        typeText: TypeText.fromPartial({
          text: '张三',
          clearFirst: true,
        }),
      }),
      intent: '在姓名输入框填写张三',
    }),
  );
  console.log(`status=${e2eResult.status} message=${e2eResult.message}`);
}

if (process.env.TZ_RUN_EXAMPLE === '1') {
  await main();
}
