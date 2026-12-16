#!/usr/bin/env node
// 生成 P7-3 自动修复标注集：10 个重复问题 Playbook（每个 5 个覆盖用例）+ 10 个未覆盖问题。
// 每个 Playbook 的 5 个覆盖用例中 4 个模拟成功、1 个模拟执行失败并验证回滚。
import { writeFileSync } from 'node:fs';
import path from 'node:path';

const playbooks = [
  {
    id: 'pb-sound',
    name: '修复没有声音',
    symptoms: ['电脑没有声音', '扬声器无声', '音量正常听不到', '音频输出设备错误'],
  },
  {
    id: 'pb-wifi',
    name: '修复 Wi-Fi 连接',
    symptoms: ['wifi 连不上', '无线网络无法连接', 'wifi 密码错误', '找不到无线网络'],
  },
  {
    id: 'pb-printer',
    name: '修复打印机脱机',
    symptoms: ['打印机脱机', '打印机离线', '打印任务卡住', '打印机无法打印'],
  },
  { id: 'pb-font', name: '修复字体太小', symptoms: ['字体太小', '字太小看不清', '显示缩放', '文字大小'] },
  {
    id: 'pb-popups',
    name: '关闭浏览器弹窗广告',
    symptoms: ['浏览器弹窗广告', '弹窗广告太多', '关闭弹窗', '浏览器通知'],
  },
  {
    id: 'pb-homepage',
    name: '恢复浏览器主页',
    symptoms: ['浏览器主页被改', '主页变成广告网站', '默认搜索引擎被改', '主页劫持'],
  },
  {
    id: 'pb-bluetooth',
    name: '修复蓝牙耳机',
    symptoms: ['蓝牙耳机没声音', '蓝牙耳机连接失败', '蓝牙无法配对', '只有一边有声音'],
  },
  {
    id: 'pb-camera',
    name: '修复摄像头',
    symptoms: ['摄像头打不开', '相机无法使用', '摄像头黑屏', '视频会议看不到画面'],
  },
  {
    id: 'pb-mic',
    name: '修复麦克风',
    symptoms: ['麦克风没声音', '对方听不到我说话', '麦克风权限', '录音没有声音'],
  },
  {
    id: 'pb-pdf',
    name: '修复 PDF 打印',
    symptoms: ['pdf 无法打印', 'pdf 打印空白', '打印 pdf 卡住', 'PDF 打印失败'],
  },
];

const cases = [];
const uncovered = [];
let caseIndex = 0;
for (const playbook of playbooks) {
  for (let i = 0; i < 5; i += 1) {
    caseIndex += 1;
    const symptom = playbook.symptoms[i % playbook.symptoms.length];
    cases.push({
      id: `case-${String(caseIndex).padStart(3, '0')}`,
      problem: `${symptom}，${playbook.name}（第 ${i + 1} 次）`,
      expected_id: playbook.id,
      simulate: i === 4 ? 'failure' : 'success',
    });
  }
}
const uncoveredProblems = [
  '系统时间不准',
  '文件无法打开',
  'U 盘读不出来',
  '输入法不见了',
  '任务栏消失了',
  '网络打印机找不到',
  '电脑开机很慢',
  'C 盘空间不足',
  '键盘按键错乱',
  '默认浏览器设置失败',
];
uncoveredProblems.forEach((problem, index) => {
  uncovered.push({ id: `uncovered-${String(index + 1).padStart(2, '0')}`, problem });
});

const dataset = {
  description: 'P7-3 自动修复标注集（10 个 Playbook ×5 个覆盖用例 + 10 个未覆盖问题）',
  playbooks,
  cases,
  uncovered,
};
const file = path.join(import.meta.dirname, 'dataset.json');
writeFileSync(file, `${JSON.stringify(dataset, null, 2)}\n`);
console.log(
  `已生成 ${playbooks.length} 个 Playbook、${cases.length} 个覆盖用例、${uncovered.length} 个未覆盖问题：${file}`,
);
