#!/usr/bin/env node
// 生成 P2-5 打码标注集（600 条合成截图元数据，含敏感区域标注）。
// 每条的 windows/elements/ocr_boxes 模拟无障碍树 + OCR 输出的归一化区域。
import { writeFileSync } from 'node:fs';
import path from 'node:path';

let state = 0x5eed2026;
const rand = () => {
  state = (state * 1664525 + 1013904223) >>> 0;
  return state / 0x100000000;
};
const pick = (items) => items[Math.floor(rand() * items.length)];
const rect = (x, y, w, h) => ({
  x: Number(x.toFixed(4)),
  y: Number(y.toFixed(4)),
  width: Number(w.toFixed(4)),
  height: Number(h.toFixed(4)),
});
const sameApp = (a, b) => a.toLowerCase() === b.toLowerCase();
const chatApps = ['WeChat', '微信', 'QQ', '钉钉', 'Telegram', 'Slack'];
const isChat = (window) =>
  [...chatApps, 'wechat', 'qq', 'telegram', 'slack', 'messages'].some((word) =>
    `${window.app} ${window.title}`.toLowerCase().includes(word.toLowerCase()),
  );
const sensitiveRegexes = [
  ['id_card', /(?:\d{17}[\dXx])/],
  ['bank_card', /(?:\d[ -]?){13,19}/],
  ['phone', /(?:\+?86[-\s]?)?1[3-9]\d{9}/],
  ['email', /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/],
];
const sensitiveKind = (text) => {
  for (const [kind, regex] of sensitiveRegexes) {
    if (regex.test(text)) return kind;
  }
  return null;
};
const sensitiveTexts = [
  ['phone', '手机号 13800138000'],
  ['phone', '联系电话 +86 13912345678'],
  ['id_card', '身份证 110101199001011234'],
  ['bank_card', '银行卡 6222 0202 0000 1234'],
  ['email', '邮箱 alice@example.com'],
];
const normalTexts = ['普通说明文字', '确定', '取消', '打印测试页', '文档标题'];
const apps = ['printui.exe', 'chrome.exe', 'Finder', 'Code.exe', 'notepad.exe'];

const dataset = [];
for (let i = 0; i < 600; i += 1) {
  const strict = i % 2 === 1;
  const grantApps = strict ? [pick(apps), pick(apps)] : [];
  const windows = [];
  const elements = [];
  const ocrBoxes = [];
  const expected = [];

  for (let w = 0; w < 2; w += 1) {
    const chat = (i + w) % 3 === 0;
    const app = chat ? pick(chatApps) : pick(apps);
    const windowItem = {
      window_id: `w${w + 1}`,
      app,
      title: chat ? `${app} 聊天` : `${app} 窗口`,
      bounds: rect(0.02 + w * 0.48, 0.05, 0.44, 0.8),
    };
    windows.push(windowItem);
    if (isChat(windowItem)) {
      expected.push({ kind: 'chat_content', bounds: windowItem.bounds });
    }
    if (strict && !grantApps.some((allowed) => sameApp(allowed, windowItem.app))) {
      expected.push({ kind: 'out_of_grant_window', bounds: windowItem.bounds });
    }
  }

  const elementCount = 1 + Math.floor(rand() * 3);
  for (let e = 0; e < elementCount; e += 1) {
    const isPassword = (i + e) % 4 === 0;
    const element = {
      role: isPassword ? 'textbox' : 'button',
      name: isPassword ? '密码' : '按钮',
      is_password: isPassword,
      bounds: rect(0.05 + e * 0.1, 0.88, 0.08, 0.04),
      window_id: 'w1',
    };
    elements.push(element);
    if (isPassword) {
      expected.push({ kind: 'password_field', bounds: element.bounds });
    }
  }

  const ocrCount = 1 + Math.floor(rand() * 3);
  for (let o = 0; o < ocrCount; o += 1) {
    const sensitive = (i + o) % 2 === 0;
    const [kind, text] = sensitive ? pick(sensitiveTexts) : [null, pick(normalTexts)];
    const box = {
      text,
      bounds: rect(0.5, 0.1 + o * 0.08, 0.3, 0.05),
      window_id: 'w2',
    };
    ocrBoxes.push(box);
    const detected = sensitive ? sensitiveKind(text) : null;
    if (detected) {
      expected.push({ kind: `sensitive_text:${detected}`, bounds: box.bounds });
    }
    void kind;
  }

  dataset.push({
    id: i,
    level: strict ? 'Strict' : 'Standard',
    grant_allowed_apps: grantApps,
    windows,
    elements,
    ocr_boxes: ocrBoxes,
    expected_regions: expected,
  });
}

const file = path.join(import.meta.dirname, 'dataset.jsonl');
writeFileSync(file, `${dataset.map((sample) => JSON.stringify(sample)).join('\n')}\n`);
console.log(`已生成 ${dataset.length} 条样本：${file}`);
