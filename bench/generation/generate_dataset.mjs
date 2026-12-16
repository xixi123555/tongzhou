#!/usr/bin/env node
// 生成 P7-2 Playbook 生成标注集：20 个人工示范/成功任务的动作序列（含参数、expect、回滚与成功校验）。
import { writeFileSync } from 'node:fs';
import path from 'node:path';

const tasks = [
  ['修复打印机脱机', '打印机脱机', ['打印机脱机', '打印机无法打印'], ['打开打印设置', '恢复打印队列']],
  ['修复没有声音', '电脑没有声音', ['电脑没有声音', '扬声器无声'], ['打开声音设置', '选择正确输出设备']],
  ['修复 Wi-Fi', 'Wi-Fi 无法连接', ['wifi 连不上', '无线网络无法连接'], ['打开网络设置', '重新连接 Wi-Fi']],
  ['调大系统字体', '字体太小', ['字体太小', '字太小看不清'], ['打开显示设置', '调整文字大小']],
  ['关闭浏览器弹窗', '浏览器弹窗广告', ['浏览器弹窗广告', '关闭弹窗'], ['打开浏览器设置', '关闭站点通知']],
  ['恢复浏览器主页', '浏览器主页被改', ['浏览器主页被改', '主页劫持'], ['打开浏览器设置', '恢复主页']],
  ['修复蓝牙耳机', '蓝牙耳机没声音', ['蓝牙耳机没声音', '蓝牙无法配对'], ['打开蓝牙设置', '重新配对耳机']],
  ['修复摄像头', '摄像头打不开', ['摄像头打不开', '摄像头黑屏'], ['打开隐私设置', '开启摄像头权限']],
  ['修复麦克风', '麦克风没声音', ['麦克风没声音', '对方听不到我说话'], ['打开隐私设置', '开启麦克风权限']],
  ['修复 PDF 打印', 'PDF 无法打印', ['pdf 无法打印', 'PDF 打印失败'], ['打开打印机列表', '重新发送 PDF']],
  ['Excel 自动求和', 'Excel 求和', ['excel 求和', 'sum 公式'], ['选中数据区域', '插入 SUM 公式']],
  [
    'Word 另存为 PDF',
    'Word 导出 PDF',
    ['word 另存为 pdf', 'Word 导出 PDF'],
    ['打开文件菜单', '选择导出 PDF'],
  ],
  ['修复邮件发送', '邮件发送失败', ['邮件发送失败', 'outlook 无法发邮件'], ['检查发件箱', '重新发送邮件']],
  ['修复 VPN', 'VPN 无法连接', ['vpn 连不上', 'VPN 拨号失败'], ['打开 VPN 设置', '重新拨号']],
  ['调节屏幕亮度', '屏幕太暗', ['屏幕太暗', '屏幕亮度无法调节'], ['打开显示设置', '调高亮度']],
  ['设置双屏扩展', '双显示器', ['双显示器', '扩展显示器'], ['打开显示设置', '选择扩展模式']],
  ['设置默认浏览器', '默认浏览器', ['默认浏览器', '设为默认浏览器'], ['打开默认应用', '选择 Chrome']],
  ['清理 C 盘', 'C 盘空间不足', ['c 盘满了', '磁盘空间不足'], ['打开磁盘清理', '清理临时文件']],
  ['关闭开机启动项', '电脑开机很慢', ['开机很慢', '启动项太多'], ['打开任务管理器', '禁用启动项']],
  ['同步系统时间', '系统时间不准', ['系统时间不准', '时间不同步'], ['打开时间设置', '立即同步时间']],
];

const tasksToDemo = tasks.slice(0, 20).map(([name, symptom, symptoms, steps], index) => ({
  id: `demo-${String(index + 1).padStart(2, '0')}`,
  input: {
    name,
    description: `人工示范：${name}`,
    applicable_os: ['macos', 'windows11'],
    applicable_apps: [],
    symptoms,
    visibility: { scope: 'organization', org_id: 'org-demo' },
    parameters: ['target_name', 'text'],
    actions: steps.map((description, stepIndex) => ({
      description,
      action_kind: stepIndex === 0 ? 'click' : 'invoke',
      target_role: stepIndex === 0 ? 'button' : 'menuitem',
      target_name: description,
      params: { text: `${symptom}-示例`, step: String(stepIndex + 1) },
      expect_condition: 'window_or_text_visible',
      expect_timeout_ms: 1500,
    })),
    rollback_actions: [
      {
        description: `撤销：${steps[steps.length - 1]}`,
        action_kind: 'click',
        target_role: 'button',
        target_name: '撤销',
        params: {},
        expect_condition: '',
        expect_timeout_ms: 0,
      },
    ],
    success_checks: [`${name}完成`, '界面恢复可操作'],
  },
}));

const dataset = { description: 'P7-2 Playbook 生成标注集（20 个示范任务）', demos: tasksToDemo };
const file = path.join(import.meta.dirname, 'dataset.json');
writeFileSync(file, `${JSON.stringify(dataset, null, 2)}\n`);
console.log(`已生成 ${tasksToDemo.length} 个示范任务：${file}`);
