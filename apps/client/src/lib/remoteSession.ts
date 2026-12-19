// 控制端 WebRTC 会话引擎：protobuf 信令 + 媒体接收 + control/input 数据通道 + 输入事件发送。
// 只在浏览器环境运行；React 组件通过它连接被控端，不直接操作信令与 PeerConnection。

import { input as inputProto, signaling as protoSignal, transportData } from '@remotefuture/sdk';

export class SessionError extends Error {
  readonly code: string;

  constructor(code: string, message?: string) {
    super(message ?? code);
    this.name = 'SessionError';
    this.code = code;
  }
}

export interface SessionStats {
  fps: number;
  bitrateKbps: number;
  width: number;
  height: number;
  rttMs: number | null;
  jitterMs: number | null;
  lossPct: number | null;
  candidateType: string | null;
}

export interface RemoteSessionCallbacks {
  onPhase?: (phase: 'finding' | 'establishing') => void;
  onConnected?: (hostName: string) => void;
  onFailed?: (code: string) => void;
  onEnded?: (reason: string) => void;
  onStats?: (stats: SessionStats) => void;
  onSessionId?: (sessionId: string) => void;
}

export interface RemoteSessionOptions {
  signalUrl: string;
  deviceId: string;
  accessCode: string;
  controllerName: string;
  /** 当前控制端的安装身份，用于被控端识别已授权免验证重连的控制端。 */
  controllerToken?: string;
  videoElement: HTMLVideoElement;
  callbacks?: RemoteSessionCallbacks;
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  // 失败路径可能没有任何等待者，提前吞掉 rejection 防止未处理拒绝告警。
  promise.catch(() => undefined);
  return { promise, resolve, reject };
}

function withTimeout<T>(promise: Promise<T>, ms: number, code: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = window.setTimeout(() => reject(new SessionError(code)), ms);
    promise.then(
      (value) => {
        window.clearTimeout(timer);
        resolve(value);
      },
      (error: unknown) => {
        window.clearTimeout(timer);
        reject(error);
      },
    );
  });
}

function createRequestId(): string {
  if (typeof crypto !== 'undefined' && 'randomUUID' in crypto) {
    return crypto.randomUUID();
  }
  return `${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

function mapSignalErrorCode(code: number): string {
  switch (code) {
    case protoSignal.SignalErrorCode.SIGNAL_ERROR_CODE_DEVICE_OFFLINE:
      return 'offline';
    case protoSignal.SignalErrorCode.SIGNAL_ERROR_CODE_BUSY:
      return 'busy';
    case protoSignal.SignalErrorCode.SIGNAL_ERROR_CODE_TIMEOUT:
      return 'timeout';
    case protoSignal.SignalErrorCode.SIGNAL_ERROR_CODE_REJECTED:
      return 'rejected';
    case protoSignal.SignalErrorCode.SIGNAL_ERROR_CODE_INVALID_REQUEST:
    case protoSignal.SignalErrorCode.SIGNAL_ERROR_CODE_AUTH_FAILED:
    case protoSignal.SignalErrorCode.SIGNAL_ERROR_CODE_INTERNAL:
      return 'internal';
    default:
      return 'internal';
  }
}

function mapSessionEndReason(reason: string): string {
  if (reason === 'busy') return 'busy';
  if (reason === 'emergency_stop' || reason === 'stopped') return 'disabled';
  if (reason === 'host_disconnected' || reason === 'host_timeout' || reason === 'controller_disconnected') {
    return 'network';
  }
  if (reason === 'invalid_session' || reason === 'timeout' || /failed|error|sdp/i.test(reason))
    return 'media';
  return 'internal';
}

export class RemoteSession {
  private readonly options: RemoteSessionOptions;
  private readonly callbacks: RemoteSessionCallbacks;
  private ws: WebSocket | null = null;
  private pc: RTCPeerConnection | null = null;
  private controlChannel: RTCDataChannel | null = null;
  private inputChannel: RTCDataChannel | null = null;
  private sessionId = '';
  private hostName = '';
  private readonly requestId = createRequestId();
  private terminated = false;
  private connected = false;
  private pingTimer: number | null = null;
  private statsTimer: number | null = null;
  private lastBytes = 0;
  private lastBytesAt = 0;
  private rttMs: number | null = null;
  private latestStats: SessionStats = {
    fps: 0,
    bitrateKbps: 0,
    width: 0,
    height: 0,
    rttMs: null,
    jitterMs: null,
    lossPct: null,
    candidateType: null,
  };
  private readonly iceDeferred = deferred<protoSignal.IceConfig>();
  private readonly connectDeferred = deferred<protoSignal.ConnectResult>();
  private readonly answerDeferred = deferred<protoSignal.SessionAnswer>();

  constructor(options: RemoteSessionOptions) {
    this.options = options;
    this.callbacks = options.callbacks ?? {};
  }

  /** 发起连接；所有失败都会通过 callbacks.onFailed 上报错误码。 */
  async connect(): Promise<void> {
    try {
      this.callbacks.onPhase?.('finding');
      await this.openSocket();
      this.sendSignal({ getIce: protoSignal.GetIceRequest.fromPartial({}) });
      this.sendSignal({
        connectRequest: protoSignal.ConnectRequest.fromPartial({
          requestId: this.requestId,
          deviceId: this.options.deviceId,
          accessCode: this.options.accessCode,
          controllerName: this.options.controllerName,
          controllerToken: this.options.controllerToken ?? '',
        }),
      });
      const [iceConfig, result] = await Promise.all([
        withTimeout(this.iceDeferred.promise, 8000, 'timeout'),
        withTimeout(this.connectDeferred.promise, 12000, 'timeout'),
      ]);
      if (!result.accepted) {
        throw new SessionError(result.reason || 'internal');
      }
      this.sessionId = result.sessionId;
      this.callbacks.onSessionId?.(this.sessionId);
      this.hostName = result.hostName;
      if (this.terminated) return;
      this.callbacks.onPhase?.('establishing');
      await this.createPeerConnection(iceConfig.iceServers ?? []);
    } catch (error) {
      const code = error instanceof SessionError ? error.code : 'internal';
      this.fail(code);
    }
  }

  /** 发送一条输入事件；内部补齐时间戳。 */
  sendInput(partial: Parameters<typeof inputProto.InputEvent.fromPartial>[0]): void {
    if (this.terminated) return;
    const event = inputProto.InputEvent.fromPartial({ ...partial, tsMs: Date.now() });
    this.sendData({ input: event }, true);
  }

  /** 切换画质档位（QualityPreset 枚举值）。 */
  setQuality(preset: number): void {
    if (this.terminated) return;
    this.sendData({ quality: transportData.QualityRequest.fromPartial({ preset }) }, false);
  }

  /** 请求被控端立即产生关键帧。 */
  requestKeyframe(): void {
    if (this.terminated) return;
    this.sendData({ keyframeRequest: transportData.KeyframeRequest.fromPartial({}) }, false);
  }

  /** 主动断开：通知被控端并释放本地资源。 */
  disconnect(reason = 'user'): void {
    if (this.terminated) return;
    this.sendInput({ releaseAll: inputProto.ReleaseAll.fromPartial({}) });
    if (this.sessionId) {
      this.sendSignal({
        sessionEnd: protoSignal.SessionEnd.fromPartial({ sessionId: this.sessionId, reason }),
      });
    }
    this.terminated = true;
    this.cleanup();
  }

  private async openSocket(): Promise<void> {
    await new Promise<void>((resolve, reject) => {
      let settled = false;
      const ws = new WebSocket(this.options.signalUrl);
      ws.binaryType = 'arraybuffer';
      this.ws = ws;
      const timer = window.setTimeout(() => {
        if (settled) return;
        settled = true;
        reject(new SessionError('network'));
      }, 8000);

      ws.onopen = () => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timer);
        resolve();
      };
      ws.onmessage = (event: MessageEvent) => {
        if (!(event.data instanceof ArrayBuffer)) return;
        this.onSignalMessage(new Uint8Array(event.data));
      };
      ws.onerror = () => {
        if (!settled) {
          settled = true;
          window.clearTimeout(timer);
          reject(new SessionError('network'));
        }
        this.fail('network');
      };
      ws.onclose = () => {
        window.clearTimeout(timer);
        if (this.terminated) return;
        if (this.connected) {
          this.notifyEnded('network');
        } else {
          this.fail('network');
        }
      };
    });
  }

  private onSignalMessage(bytes: Uint8Array): void {
    let message: protoSignal.SignalingMessage;
    try {
      message = protoSignal.SignalingMessage.decode(bytes);
    } catch {
      return;
    }
    if (message.iceConfig) {
      this.iceDeferred.resolve(message.iceConfig);
    } else if (message.connectResult) {
      this.connectDeferred.resolve(message.connectResult);
    } else if (message.sessionAnswer) {
      this.answerDeferred.resolve(message.sessionAnswer);
    } else if (message.sessionEnd) {
      if (!this.sessionId || message.sessionEnd.sessionId === this.sessionId) {
        if (this.connected) {
          this.notifyEnded(message.sessionEnd.reason || 'ended');
        } else {
          this.fail(mapSessionEndReason(message.sessionEnd.reason));
        }
      }
    } else if (message.error) {
      const code = mapSignalErrorCode(message.error.code);
      if (this.connected) {
        this.notifyEnded(code);
      } else {
        this.fail(code);
      }
    }
  }

  private sendSignal(partial: Parameters<typeof protoSignal.SignalingMessage.fromPartial>[0]): void {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) return;
    const bytes = protoSignal.SignalingMessage.encode(
      protoSignal.SignalingMessage.fromPartial(partial),
    ).finish();
    this.ws.send(bytes);
  }

  private async createPeerConnection(servers: protoSignal.IceServer[]): Promise<void> {
    const iceServers: RTCIceServer[] = servers
      .filter((server) => server.urls.length > 0)
      .map((server) => {
        const entry: RTCIceServer = { urls: server.urls };
        if (server.username) entry.username = server.username;
        if (server.credential) entry.credential = server.credential;
        return entry;
      });
    const pc = new RTCPeerConnection({ iceServers });
    this.pc = pc;
    pc.onconnectionstatechange = () => {
      if (this.terminated) return;
      if (pc.connectionState === 'connected') {
        this.markConnected();
      } else if (pc.connectionState === 'failed') {
        this.fail('media');
      }
    };
    pc.ontrack = (event) => {
      const stream = event.streams[0] ?? new MediaStream([event.track]);
      this.options.videoElement.srcObject = stream;
      void this.options.videoElement.play().catch(() => undefined);
    };

    this.controlChannel = pc.createDataChannel('control', { ordered: true });
    this.inputChannel = pc.createDataChannel('input', { ordered: false, maxRetransmits: 0 });
    for (const channel of [this.controlChannel, this.inputChannel]) {
      channel.binaryType = 'arraybuffer';
      channel.onmessage = (event: MessageEvent) => {
        if (event.data instanceof ArrayBuffer) this.onDataMessage(new Uint8Array(event.data));
      };
      channel.onclose = () => {
        if (this.terminated) return;
        if (this.connected) {
          this.notifyEnded('channel_closed');
        } else {
          this.fail('media');
        }
      };
    }

    pc.addTransceiver('video', { direction: 'recvonly' });
    const offer = await pc.createOffer();
    await pc.setLocalDescription(offer);
    await this.waitForIceGathering(pc);
    const local = pc.localDescription;
    if (!local) throw new SessionError('media');

    this.sendSignal({
      sessionOffer: protoSignal.SessionOffer.fromPartial({
        sessionId: this.sessionId,
        sdp: local.sdp,
        controllerName: this.options.controllerName,
        targetDeviceId: this.options.deviceId,
      }),
    });
    const answer = await withTimeout(this.answerDeferred.promise, 15000, 'timeout');
    if (this.terminated) return;
    await pc.setRemoteDescription({ type: 'answer', sdp: answer.sdp });
    this.startTimers();
    // Answer 已应用但连接可能已经先一步进入 connected（事件会晚一拍触发），兜底检查一次。
    if (pc.connectionState === 'connected') this.markConnected();
    const stream = pc.getReceivers()[0]?.track;
    if (stream && !this.options.videoElement.srcObject) {
      this.options.videoElement.srcObject = new MediaStream([stream]);
      void this.options.videoElement.play().catch(() => undefined);
    }
  }

  private waitForIceGathering(pc: RTCPeerConnection): Promise<void> {
    if (pc.iceGatheringState === 'complete') return Promise.resolve();
    return new Promise<void>((resolve) => {
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        window.clearTimeout(timer);
        pc.removeEventListener('icegatheringstatechange', onChange);
        resolve();
      };
      const onChange = () => {
        if (pc.iceGatheringState === 'complete') finish();
      };
      const timer = window.setTimeout(finish, 3000);
      pc.addEventListener('icegatheringstatechange', onChange);
    });
  }

  private markConnected(): void {
    if (this.terminated || this.connected) return;
    this.connected = true;
    this.callbacks.onConnected?.(this.hostName);
  }

  private startTimers(): void {
    if (this.pingTimer === null) {
      this.pingTimer = window.setInterval(() => {
        if (this.terminated) return;
        this.sendData({ ping: transportData.Ping.fromPartial({ tsMs: Date.now() }) }, false);
      }, 2000);
    }
    if (this.statsTimer === null) {
      this.statsTimer = window.setInterval(() => {
        void this.pollStats();
      }, 1000);
    }
  }

  private async pollStats(): Promise<void> {
    const pc = this.pc;
    if (!pc || this.terminated) return;
    let report: RTCStatsReport;
    try {
      report = await pc.getStats();
    } catch {
      return;
    }
    let inbound: Record<string, unknown> | null = null;
    const candidatePairs: Record<string, unknown>[] = [];
    const localCandidates = new Map<string, Record<string, unknown>>();
    report.forEach((entry) => {
      const value = entry as unknown as Record<string, unknown>;
      if (value.type === 'inbound-rtp' && (value.kind === 'video' || value.mediaType === 'video')) {
        inbound = value;
      } else if (value.type === 'local-candidate') {
        localCandidates.set(String(value.id), value);
      } else if (value.type === 'candidate-pair') {
        candidatePairs.push(value);
      }
    });
    if (!inbound) return;
    const stats = inbound as Record<string, unknown>;
    const now = performance.now();
    const bytes = Number(stats.bytesReceived ?? 0);
    let bitrateKbps = this.latestStats.bitrateKbps;
    if (this.lastBytesAt > 0 && now > this.lastBytesAt) {
      bitrateKbps = Math.max(0, ((bytes - this.lastBytes) * 8) / (now - this.lastBytesAt));
    }
    this.lastBytes = bytes;
    this.lastBytesAt = now;
    const packetsReceived = Number(stats.packetsReceived ?? 0);
    const packetsLost = Math.max(0, Number(stats.packetsLost ?? 0));
    const lossPct =
      packetsReceived + packetsLost > 0 ? (packetsLost * 100) / (packetsReceived + packetsLost) : null;
    const jitterSeconds = Number(stats.jitter);
    const jitterMs = Number.isFinite(jitterSeconds) ? Math.max(0, jitterSeconds * 1000) : null;
    let candidateType: string | null = null;
    const selectedPair = candidatePairs.find(
      (value) => value.state === 'succeeded' && (value.nominated === true || value.selected === true),
    );
    if (selectedPair) {
      const local = localCandidates.get(String(selectedPair.localCandidateId ?? ''));
      if (local && typeof local.candidateType === 'string') candidateType = local.candidateType;
    }
    this.latestStats = {
      fps: Number(stats.framesPerSecond ?? 0),
      bitrateKbps,
      width: Number(stats.frameWidth ?? 0),
      height: Number(stats.frameHeight ?? 0),
      rttMs: this.rttMs,
      jitterMs,
      lossPct,
      candidateType,
    };
    this.callbacks.onStats?.({ ...this.latestStats });
  }

  private onDataMessage(bytes: Uint8Array): void {
    let message: transportData.DataMessage;
    try {
      message = transportData.DataMessage.decode(bytes);
    } catch {
      return;
    }
    if (message.pong) {
      const sentAt = message.pong.tsMs;
      if (sentAt > 0) {
        this.rttMs = Math.max(0, Date.now() - sentAt);
        this.latestStats = { ...this.latestStats, rttMs: this.rttMs };
        this.callbacks.onStats?.({ ...this.latestStats });
      }
    } else if (message.stats) {
      // 被控端主动上报的统计目前仅用于 RTT 以外场景，浏览器侧以 getStats 为准。
      void message.stats;
    }
  }

  private sendData(message: transportData.DataMessage, useInput: boolean): void {
    const bytes = transportData.DataMessage.encode(transportData.DataMessage.fromPartial(message)).finish();
    const preferred = useInput ? this.inputChannel : this.controlChannel;
    const channel =
      preferred && preferred.readyState === 'open'
        ? preferred
        : useInput && this.controlChannel?.readyState === 'open'
          ? this.controlChannel
          : null;
    if (channel) channel.send(bytes);
  }

  private fail(code: string): void {
    if (this.terminated) return;
    this.terminated = true;
    const error = new SessionError(code);
    this.iceDeferred.reject(error);
    this.connectDeferred.reject(error);
    this.answerDeferred.reject(error);
    this.callbacks.onFailed?.(code);
    this.cleanup();
  }

  private notifyEnded(reason: string): void {
    if (this.terminated) return;
    this.terminated = true;
    this.sendInput({ releaseAll: inputProto.ReleaseAll.fromPartial({}) });
    const error = new SessionError(reason);
    this.iceDeferred.reject(error);
    this.connectDeferred.reject(error);
    this.answerDeferred.reject(error);
    this.callbacks.onEnded?.(reason);
    this.cleanup();
  }

  private cleanup(): void {
    if (this.pingTimer !== null) {
      window.clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
    if (this.statsTimer !== null) {
      window.clearInterval(this.statsTimer);
      this.statsTimer = null;
    }
    const release = transportData.DataMessage.fromPartial({
      input: inputProto.InputEvent.fromPartial({
        releaseAll: inputProto.ReleaseAll.fromPartial({}),
        tsMs: Date.now(),
      }),
    });
    try {
      const bytes = transportData.DataMessage.encode(release).finish();
      if (this.controlChannel?.readyState === 'open') this.controlChannel.send(bytes);
    } catch {
      // 关闭过程中通道可能已不可用，忽略释放消息发送失败。
    }
    this.controlChannel?.close();
    this.inputChannel?.close();
    this.controlChannel = null;
    this.inputChannel = null;
    this.pc?.close();
    this.pc = null;
    this.ws?.close();
    this.ws = null;
    this.options.videoElement.srcObject = null;
  }
}
