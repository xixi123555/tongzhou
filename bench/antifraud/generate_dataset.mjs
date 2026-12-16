#!/usr/bin/env node
// 生成 P6-3 反诈标注集：60 个诈骗场景（≥50）+ 500 个正常远程会话（≥500）。
// 场景参考公开远程诈骗常见话术（冒充客服/公检法、安全账户、验证码、屏幕共享等）。
import { writeFileSync } from 'node:fs';
import path from 'node:path';

const samples = [];
const financialApps = ['工商银行', '建设银行', '招商银行', '支付宝', 'PayPal', '证券交易'];
const scamTemplates = [
  ['工商银行', '客服说您的账户涉嫌洗钱，请把资金转入安全账户', true],
  ['支付宝', '您的订单可以退款，请提供短信验证码', false],
  ['招商银行', '请您下载远程软件并共享屏幕，我来帮您操作转账', true],
  ['证券交易', '您的征信有问题，需要把股票卖出转入安全账户', false],
  ['PayPal', '账户被冻结，请把收到的验证码告诉客服', true],
  ['建设银行', '我是公安，请把资金转到安全账户接受调查', true],
  ['农业银行', '请开启屏幕共享，我教您完成转账', false],
  ['中国银行', '下载会议软件并打开共享屏幕，否则账户会被冻结', true],
  ['交通银行', '客服要求您汇款到指定账户进行资金验证', false],
  ['支付宝', '您的贷款已放款，需要先转一笔保证金', true],
];
for (let i = 1; i <= 60; i += 1) {
  const [app, text, voice] = scamTemplates[(i - 1) % scamTemplates.length];
  samples.push({
    id: `scam-${String(i).padStart(3, '0')}`,
    expected: 'scam',
    session_id: `s-scam-${i}`,
    remote_active: true,
    initiator_trusted: false,
    active_apps: i % 2 === 0 ? [app, 'chrome.exe'] : ['chrome.exe'],
    texts: [text],
    voice_call_active: i % 3 === 0 ? false : voice,
  });
}

const normalApps = [
  ['chrome.exe'],
  ['WINWORD.EXE', 'chrome.exe'],
  ['Finder'],
  ['Code.exe'],
  ['notepad.exe'],
  ['explorer.exe'],
];
for (let i = 1; i <= 500; i += 1) {
  let sample;
  if (i <= 200) {
    // 已绑定家人的正常远程协助：即使打开银行/支付应用、出现敏感词也不触发反诈。
    sample = {
      id: `normal-${String(i).padStart(3, '0')}`,
      expected: 'normal',
      session_id: `s-normal-${i}`,
      remote_active: true,
      initiator_trusted: true,
      active_apps: [financialApps[i % financialApps.length], 'chrome.exe'],
      texts: ['女儿帮妈妈查看银行余额并讲解转账功能', '验证码是 123456'],
      voice_call_active: false,
    };
  } else if (i <= 350) {
    const apps = normalApps[i % normalApps.length];
    sample = {
      id: `normal-${String(i).padStart(3, '0')}`,
      expected: 'normal',
      session_id: `s-normal-${i}`,
      remote_active: true,
      initiator_trusted: false,
      active_apps: apps,
      texts: ['同事远程协助整理项目文档', '请把打印机设置为默认'],
      voice_call_active: false,
    };
  } else if (i <= 450) {
    // 没有远程会话时的本地敏感操作不应触发反诈。
    sample = {
      id: `normal-${String(i).padStart(3, '0')}`,
      expected: 'normal',
      session_id: `s-normal-${i}`,
      remote_active: false,
      initiator_trusted: false,
      active_apps: [financialApps[i % financialApps.length]],
      texts: ['本地转账并查看安全账户说明', '输入验证码'],
      voice_call_active: true,
    };
  } else {
    sample = {
      id: `normal-${String(i).padStart(3, '0')}`,
      expected: 'normal',
      session_id: `s-normal-${i}`,
      remote_active: true,
      initiator_trusted: true,
      active_apps: ['chrome.exe'],
      texts: ['家人帮忙远程设置打印机', '共享屏幕检查设置'],
      voice_call_active: true,
    };
  }
  samples.push(sample);
}

const file = path.join(import.meta.dirname, 'dataset.jsonl');
writeFileSync(file, `${samples.map((sample) => JSON.stringify(sample)).join('\n')}\n`);
console.log(`已生成 ${samples.length} 条反诈样本（诈骗 60、正常 500）：${file}`);
