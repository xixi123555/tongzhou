#!/usr/bin/env node
// 生成 P9-1 跨设备文件索引标注集：1000 个文件（4 台设备）、100 条带期望文件的查询。
import { writeFileSync } from 'node:fs';
import path from 'node:path';

const people = [
  '王总',
  '李经理',
  '张老师',
  '陈工',
  '刘医生',
  '赵律师',
  '周主管',
  '吴教授',
  '郑会计',
  '孙总监',
];
const topics = [
  '季度汇报',
  '年度预算',
  '项目计划',
  '销售数据',
  '培训材料',
  '产品发布',
  '市场调研',
  '合同审核',
  '财务报表',
  '技术方案',
];
const extensions = ['pptx', 'docx', 'xlsx', 'pdf', 'md'];
const baseTs = 1_760_000_000_000;
const day = 24 * 60 * 60 * 1000;
const devices = ['device-home', 'device-office', 'device-laptop', 'device-phone'];
const files = [];
const queries = [];

let targetIndex = 0;
for (let p = 0; p < people.length; p += 1) {
  for (let t = 0; t < topics.length; t += 1) {
    targetIndex += 1;
    const person = people[p];
    const topic = topics[t];
    const extension = extensions[(p + t) % extensions.length];
    const id = `target-${String(targetIndex).padStart(3, '0')}`;
    const modified = baseTs + (targetIndex % 30) * day;
    const name = `${person}-${topic}-${String(2026)}.${extension}`;
    files.push({
      id,
      device_id: devices[targetIndex % devices.length],
      name,
      extension,
      modified_ts_ms: modified,
      size_bytes: 50_000 + targetIndex * 137,
      tags: [person, topic, extension],
      body: `${person}的${topic}文件，包含${topic}相关的内容与数据，编号 ${targetIndex}。`,
    });
    const queryTemplates = [
      `帮我找${person}的${topic}文件`,
      `上周${person}发来的${topic}资料`,
      `查找${person}的${topic}${extension}文档`,
      `${topic} ${person} ${extension} 文件`,
    ];
    queries.push({ query: queryTemplates[(targetIndex - 1) % queryTemplates.length], expected_id: id });
  }
}

for (let i = 1; i <= 900; i += 1) {
  const extension = extensions[i % extensions.length];
  const name = `工作文件-${String(i).padStart(4, '0')}.${extension}`;
  files.push({
    id: `decoy-${String(i).padStart(4, '0')}`,
    device_id: devices[i % devices.length],
    name,
    extension,
    modified_ts_ms: baseTs + (i % 60) * day,
    size_bytes: 1_000 + i * 31,
    tags: ['工作', '文档', `编号${i}`],
    body: `普通工作文档 ${i}，包含日常记录与编号信息，没有特定负责人和主题。`,
  });
}

const dataset = {
  description: 'P9-1 跨设备文件语义索引标注集（1000 个文件、100 条标注查询）',
  files,
  queries,
};
const file = path.join(import.meta.dirname, 'dataset.json');
writeFileSync(file, `${JSON.stringify(dataset)}\n`);
console.log(`已生成 ${files.length} 个文件、${queries.length} 条查询：${file}`);
