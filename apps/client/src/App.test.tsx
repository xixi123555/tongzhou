import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from './App';

describe('App', () => {
  it('显示产品名', () => {
    render(<App />);
    expect(screen.getByText('remoteFuture')).toBeTruthy();
  });
});
