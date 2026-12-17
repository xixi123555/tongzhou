import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { App } from './App';

describe('App', () => {
  afterEach(cleanup);

  it('显示产品名', () => {
    render(<App />);
    expect(screen.getByText('remoteFuture')).toBeTruthy();
  });

  it('从导航打开设置页', () => {
    render(<App />);
    fireEvent.click(screen.getByRole('button', { name: '设置' }));
    expect(screen.getByRole('heading', { name: '设置' })).toBeTruthy();
    expect(screen.getByLabelText('服务器地址')).toBeTruthy();
  });
});
