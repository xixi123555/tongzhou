import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Avatar } from '../src/components/Avatar';
import { Badge } from '../src/components/Badge';
import { Button } from '../src/components/Button';
import { Card } from '../src/components/Card';
import { Dialog } from '../src/components/Dialog';
import { EmptyState } from '../src/components/EmptyState';
import { IconButton } from '../src/components/IconButton';
import { Input } from '../src/components/Input';
import { Skeleton } from '../src/components/Skeleton';
import { Switch } from '../src/components/Switch';
import { Tabs } from '../src/components/Tabs';
import { Timeline } from '../src/components/Timeline';
import { Toast } from '../src/components/Toast';
import { Tooltip } from '../src/components/Tooltip';

afterEach(cleanup);

describe('Button', () => {
  it('点击触发回调', async () => {
    const onClick = vi.fn();
    render(<Button onClick={onClick}>连接</Button>);
    await userEvent.click(screen.getByRole('button', { name: '连接' }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it('loading 时禁用并标记 aria-busy', () => {
    const onClick = vi.fn();
    render(
      <Button loading onClick={onClick}>
        正在连接
      </Button>,
    );
    const button = screen.getByRole('button', { name: '正在连接' });
    expect(button.hasAttribute('disabled')).toBe(true);
    expect(button.getAttribute('aria-busy')).toBe('true');
  });

  it('disabled 时不触发点击', async () => {
    const onClick = vi.fn();
    render(
      <Button disabled onClick={onClick}>
        不可用
      </Button>,
    );
    await userEvent.click(screen.getByRole('button', { name: '不可用' }));
    expect(onClick).not.toHaveBeenCalled();
  });
});

describe('IconButton', () => {
  it('以 label 作为无障碍名称并可点击', async () => {
    const onClick = vi.fn();
    render(<IconButton icon={<span>×</span>} label="关闭" onClick={onClick} />);
    const button = screen.getByRole('button', { name: '关闭' });
    expect(button.getAttribute('title')).toBe('关闭');
    await userEvent.click(button);
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

describe('Input', () => {
  it('label 关联输入框并支持输入', async () => {
    const user = userEvent.setup();
    render(<Input label="设备码" />);
    const input = screen.getByLabelText('设备码');
    await user.type(input, '123456789');
    expect((input as HTMLInputElement).value).toBe('123456789');
  });

  it('错误状态标注 aria-invalid 并关联说明', () => {
    render(<Input label="设备码" error="设备码不正确" hint="不应显示" />);
    const input = screen.getByLabelText('设备码');
    const alert = screen.getByRole('alert');
    expect(input.getAttribute('aria-invalid')).toBe('true');
    expect(input.getAttribute('aria-describedby')).toBe(alert.id);
    expect(screen.queryByText('不应显示')).toBeNull();
  });
});

describe('Card', () => {
  it('渲染标题、描述、内容与页脚', () => {
    render(
      <Card title="我的电脑" description="在线" footer={<span>页脚操作</span>}>
        <p>正文</p>
      </Card>,
    );
    expect(screen.getByRole('heading', { name: '我的电脑' })).toBeTruthy();
    expect(screen.getByText('在线')).toBeTruthy();
    expect(screen.getByText('正文')).toBeTruthy();
    expect(screen.getByText('页脚操作')).toBeTruthy();
  });
});

describe('Dialog', () => {
  it('关闭时什么都不渲染', () => {
    render(<Dialog open={false} onClose={() => undefined} title="标题" closeLabel="关闭" />);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('渲染模态语义，支持关闭按钮与 Escape', async () => {
    const onClose = vi.fn();
    render(<Dialog open onClose={onClose} title="确认" description="说明" closeLabel="关闭" />);
    const dialog = screen.getByRole('dialog');
    expect(dialog.getAttribute('aria-modal')).toBe('true');
    expect(dialog.getAttribute('aria-labelledby')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: '关闭' }));
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(2);
  });
});

describe('Toast', () => {
  it('危险通知使用 alert 语义并可关闭', async () => {
    const onDismiss = vi.fn();
    render(
      <Toast
        variant="danger"
        title="连接已断开"
        description="对方设备已离线"
        dismissLabel="关闭通知"
        onDismiss={onDismiss}
      />,
    );
    expect(screen.getByRole('alert')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: '关闭通知' }));
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it('普通通知使用 status 语义', () => {
    render(<Toast variant="info" title="已连接" />);
    expect(screen.getByRole('status')).toBeTruthy();
  });
});

describe('Tooltip', () => {
  it('悬停与聚焦时显示，移开后隐藏', () => {
    render(
      <Tooltip content="切换到全屏">
        <button type="button">全屏</button>
      </Tooltip>,
    );
    const button = screen.getByRole('button', { name: '全屏' });
    expect(screen.queryByRole('tooltip')).toBeNull();
    fireEvent.mouseEnter(button.parentElement!);
    expect(screen.getByRole('tooltip').textContent).toBe('切换到全屏');
    expect(button.getAttribute('aria-describedby')).toBe(screen.getByRole('tooltip').id);
    fireEvent.mouseLeave(button.parentElement!);
    expect(screen.queryByRole('tooltip')).toBeNull();

    fireEvent.focus(button);
    expect(screen.getByRole('tooltip')).toBeTruthy();
    fireEvent.blur(button);
    expect(screen.queryByRole('tooltip')).toBeNull();
  });
});

describe('Switch', () => {
  it('切换时回调新状态并反映 aria-checked', async () => {
    const onCheckedChange = vi.fn();
    const { rerender } = render(
      <Switch checked={false} onCheckedChange={onCheckedChange} label="允许远程协助" />,
    );
    const toggle = screen.getByRole('switch', { name: '允许远程协助' });
    expect(toggle.getAttribute('aria-checked')).toBe('false');
    await userEvent.click(toggle);
    expect(onCheckedChange).toHaveBeenCalledWith(true);
    rerender(<Switch checked onCheckedChange={onCheckedChange} label="允许远程协助" />);
    expect(screen.getByRole('switch', { name: '允许远程协助' }).getAttribute('aria-checked')).toBe('true');
  });

  it('禁用时点击不回调', async () => {
    const onCheckedChange = vi.fn();
    render(<Switch checked={false} onCheckedChange={onCheckedChange} label="禁用" disabled />);
    await userEvent.click(screen.getByRole('switch', { name: '禁用' }));
    expect(onCheckedChange).not.toHaveBeenCalled();
  });
});

describe('Tabs', () => {
  const items = [
    { id: 'security', label: '安全', content: '授权与审批' },
    { id: 'quality', label: '画质', content: '画质档位' },
    { id: 'shortcuts', label: '快捷键', content: '快捷键列表' },
  ];

  it('点击标签切换面板并回调', async () => {
    const onValueChange = vi.fn();
    render(<Tabs items={items} label="设置" onValueChange={onValueChange} />);
    expect(screen.getByRole('tabpanel').textContent).toBe('授权与审批');
    await userEvent.click(screen.getByRole('tab', { name: '画质' }));
    expect(onValueChange).toHaveBeenCalledWith('quality');
    expect(screen.getByRole('tabpanel').textContent).toBe('画质档位');
    expect(screen.getByRole('tab', { name: '画质' }).getAttribute('aria-selected')).toBe('true');
  });

  it('方向键移动选中项并跳过禁用项', () => {
    render(
      <Tabs
        label="设置"
        items={[
          items[0]!,
          { ...items[1]!, disabled: true },
          { id: 'shortcuts', label: '快捷键', content: '快捷键列表' },
        ]}
      />,
    );
    const security = screen.getByRole('tab', { name: '安全' });
    fireEvent.keyDown(security, { key: 'ArrowRight' });
    expect(screen.getByRole('tab', { name: '快捷键' }).getAttribute('aria-selected')).toBe('true');
    expect(screen.getByRole('tabpanel').textContent).toBe('快捷键列表');
  });
});

describe('Timeline', () => {
  it('渲染步骤并标记当前步骤', () => {
    render(
      <Timeline
        label="AI 步骤"
        items={[
          { id: '1', title: '打开设置', status: 'success', meta: '120 ms' },
          { id: '2', title: '点击按钮', status: 'active', meta: '进行中' },
        ]}
      />,
    );
    expect(screen.getByRole('list').getAttribute('aria-label')).toBe('AI 步骤');
    const active = screen.getByText('点击按钮').closest('li');
    expect(active?.getAttribute('aria-current')).toBe('step');
  });
});

describe('Badge 与 Avatar', () => {
  it('Badge 渲染文本', () => {
    render(<Badge tone="ai">AI 执行</Badge>);
    expect(screen.getByText('AI 执行')).toBeTruthy();
  });

  it('Avatar 无图片时显示姓名首字，有图片时使用 alt', () => {
    const { rerender } = render(<Avatar name="林晓" />);
    expect(screen.getByRole('img', { name: '林晓' }).textContent).toBe('林晓');
    rerender(<Avatar name="林晓" src="data:image/png;base64,AA==" />);
    expect(screen.getByAltText('林晓')).toBeTruthy();
  });
});

describe('Skeleton 与 EmptyState', () => {
  it('Skeleton 有 label 时作为状态播报，否则隐藏', () => {
    const { rerender } = render(<Skeleton label="正在加载" />);
    expect(screen.getByRole('status', { name: '正在加载' })).toBeTruthy();
    rerender(<Skeleton />);
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('EmptyState 渲染标题、描述与操作', () => {
    render(<EmptyState title="还没有设备" description="在另一台电脑上安装" action={<button>连接</button>} />);
    expect(screen.getByText('还没有设备')).toBeTruthy();
    expect(screen.getByText('在另一台电脑上安装')).toBeTruthy();
    expect(screen.getByRole('button', { name: '连接' })).toBeTruthy();
  });
});
