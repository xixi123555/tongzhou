import { describe, expect, it } from 'vitest';
import { defaultSignalUrl, defaultSignalUrlFor, normalizeSignalUrl, resolveSignalUrl } from './signalUrl';

describe('signalUrl', () => {
  it('normalizes ws/wss addresses and fills the default /ws path', () => {
    expect(normalizeSignalUrl(' wss://example.com ')).toBe('wss://example.com/ws');
    expect(normalizeSignalUrl('ws://127.0.0.1:7002/')).toBe('ws://127.0.0.1:7002/ws');
    expect(normalizeSignalUrl('wss://tthh.top/remotefuture/ws/')).toBe('wss://tthh.top/remotefuture/ws');
  });

  it('rejects non-ws addresses, empty hosts and whitespace', () => {
    expect(normalizeSignalUrl('https://example.com')).toBeNull();
    expect(normalizeSignalUrl('ws://')).toBeNull();
    expect(normalizeSignalUrl('')).toBeNull();
    expect(normalizeSignalUrl('ws://example.com/a b')).toBeNull();
  });

  it('prefers the local setting over the build default', () => {
    expect(resolveSignalUrl('wss://custom.example/ws')).toBe('wss://custom.example/ws');
    expect(resolveSignalUrl('')).toBe(defaultSignalUrl());
  });

  it('uses the cloud relay in packaged builds and local signaling in dev', () => {
    expect(defaultSignalUrlFor(undefined, false)).toBe('wss://tthh.top/remotefuture/ws');
    expect(defaultSignalUrlFor('  ', false)).toBe('wss://tthh.top/remotefuture/ws');
    expect(defaultSignalUrlFor(undefined, true)).toBe('ws://127.0.0.1:7002/ws');
    expect(defaultSignalUrlFor(' wss://relay.example.com/ws ', false)).toBe('wss://relay.example.com/ws');
  });
});
