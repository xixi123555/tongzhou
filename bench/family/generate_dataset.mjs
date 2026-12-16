#!/usr/bin/env node
// 生成 P6-2 家庭常见问题标注集：60 个问题（≥50），其中 50 个由 P7-1 的 25 个 Playbook 覆盖，
// 10 个未覆盖；覆盖用例中 40 个模拟修复成功、10 个模拟失败并生成诊断摘要。
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';

const playbookDataset = JSON.parse(
  readFileSync(path.join(import.meta.dirname, '..', 'playbook', 'dataset.json'), 'utf8'),
);
const playbooks = playbookDataset.playbooks;
const cases = [];
let index = 0;
for (let p = 0; p < playbooks.length; p += 1) {
  const playbook = playbooks[p];
  for (let j = 0; j < 2; j += 1) {
    index += 1;
    const symptom = playbook.symptoms[j % playbook.symptoms.length] ?? playbook.name;
    // 前 15 个 Playbook 两个用例都成功；其余 10 个第一个成功、第二个失败。
    const simulate = p < 15 || j === 0 ? 'success' : 'failure';
    cases.push({
      id: `family-${String(index).padStart(3, '0')}`,
      problem: `${symptom}，${playbook.name}怎么处理`,
      expected_playbook_id: playbook.id,
      simulate,
    });
  }
}
const uncovered = [
  'U 盘读不出来怎么办',
  '回收站清空后如何恢复文件',
  '桌面图标不见了怎么办',
  '壁纸无法更换怎么办',
  '电脑睡眠后无法唤醒',
  '锁屏密码忘记了怎么办',
  '手机投屏搜不到电脑',
  '读卡器识别不到存储卡',
  '电脑风扇声音很吵',
  '电脑开机很慢怎么办',
];
uncovered.forEach((problem, i) => {
  cases.push({
    id: `family-${String(51 + i).padStart(3, '0')}`,
    problem,
    expected_playbook_id: null,
    simulate: 'uncovered',
  });
});

const dataset = {
  description: 'P6-2 家庭常见问题标注集（60 个问题：50 个 Playbook 覆盖、10 个未覆盖）',
  cases,
};
const file = path.join(import.meta.dirname, 'dataset.json');
writeFileSync(file, `${JSON.stringify(dataset, null, 2)}\n`);
console.log(
  `已生成 ${cases.length} 个家庭问题（覆盖 ${cases.filter((c) => c.expected_playbook_id).length}）：${file}`,
);
