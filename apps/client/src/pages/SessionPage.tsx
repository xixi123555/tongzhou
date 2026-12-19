// 远程会话页：连接进度、远程画面、键鼠输入、画质切换、全屏与断开。
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type {
  CompositionEvent as ReactCompositionEvent,
  FormEvent,
  KeyboardEvent as ReactKeyboardEvent,
  PointerEvent as ReactPointerEvent,
} from 'react';
import { AiCollabPanel, Badge, Button, Card, Timeline } from '@remotefuture/ui';
import type { TimelineItem } from '@remotefuture/ui';
import { input as inputProto, transportData } from '@remotefuture/sdk';
import { cn } from '@remotefuture/ui';
import { errorMessage, t } from '../i18n';
import { isSpecialKey, keyCodeFromEvent, pointerButtonFromEvent } from '../lib/keymap';
import { RemoteSession } from '../lib/remoteSession';
import { getControllerToken } from '../lib/controllerIdentity';
import { applyGatewayEvent, INITIAL_AI_EVENT_STATE } from '../lib/aiEvents';
import type { AiEventState } from '../lib/aiEvents';
import { subscribeSessionEvents } from '../lib/gatewayEvents';
import { defaultGatewayUrl, gatewayToken } from '../lib/approvals';
import type { SessionStats } from '../lib/remoteSession';
import { useAppStore } from '../store';

export interface SessionPageProps {
  signalUrl: string;
  deviceId: string;
  accessCode: string;
  onExit: () => void;
  onRetry?: () => void;
}

type Phase = 'finding' | 'establishing' | 'connected';
type Failure = { kind: 'failed'; code: string } | { kind: 'ended'; reason: string };

const EMPTY_STATS: SessionStats = {
  fps: 0,
  bitrateKbps: 0,
  width: 0,
  height: 0,
  rttMs: null,
  jitterMs: null,
  lossPct: null,
  candidateType: null,
};

function normalizedPoint(
  video: HTMLVideoElement,
  clientX: number,
  clientY: number,
): { x: number; y: number } | null {
  const rect = video.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return null;
  const videoWidth = video.videoWidth || rect.width;
  const videoHeight = video.videoHeight || rect.height;
  const scale = Math.min(rect.width / videoWidth, rect.height / videoHeight);
  const displayWidth = videoWidth * scale;
  const displayHeight = videoHeight * scale;
  const offsetX = rect.left + (rect.width - displayWidth) / 2;
  const offsetY = rect.top + (rect.height - displayHeight) / 2;
  const x = (clientX - offsetX) / displayWidth;
  const y = (clientY - offsetY) / displayHeight;
  return { x: Math.min(1, Math.max(0, x)), y: Math.min(1, Math.max(0, y)) };
}

export function SessionPage({ signalUrl, deviceId, accessCode, onExit, onRetry }: SessionPageProps) {
  const [phase, setPhase] = useState<Phase>('finding');
  const [hostName, setHostName] = useState('');
  const [failure, setFailure] = useState<Failure | null>(null);
  const [stats, setStats] = useState<SessionStats>(EMPTY_STATS);
  const [quality, setQuality] = useState<number>(transportData.QualityPreset.QUALITY_PRESET_AUTO);
  const [toolbarVisible, setToolbarVisible] = useState(true);
  const [fullscreen, setFullscreen] = useState(false);
  const [gatewaySessionId, setGatewaySessionId] = useState('');
  const [ai, setAi] = useState<AiEventState>(INITIAL_AI_EVENT_STATE);

  const pageRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const sessionRef = useRef<RemoteSession | null>(null);
  const toolbarTimer = useRef<number | null>(null);
  const composingRef = useRef(false);
  const pendingPoint = useRef<{ x: number; y: number } | null>(null);
  const moveFrame = useRef<number | null>(null);
  const addRecent = useAppStore((state) => state.addRecent);

  const revealToolbar = useCallback(() => {
    setToolbarVisible(true);
    if (toolbarTimer.current !== null) window.clearTimeout(toolbarTimer.current);
    toolbarTimer.current = window.setTimeout(() => setToolbarVisible(false), 2600);
  }, []);

  // 建立会话；组件卸载时主动断开。
  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    const session = new RemoteSession({
      signalUrl,
      deviceId,
      accessCode,
      controllerName: t('app.controllerName'),
      controllerToken: getControllerToken(),
      videoElement: video,
      callbacks: {
        onPhase: (next) => setPhase(next),
        onConnected: (name) => {
          setPhase('connected');
          setHostName(name);
          setFailure(null);
          addRecent({ deviceId, hostName: name, lastConnectedAt: Date.now() });
          inputRef.current?.focus({ preventScroll: true });
          revealToolbar();
        },
        onFailed: (code) => setFailure({ kind: 'failed', code }),
        onEnded: (reason) => setFailure({ kind: 'ended', reason }),
        onStats: (value) => setStats(value),
        onSessionId: (id) => setGatewaySessionId(id),
      },
    });
    sessionRef.current = session;
    void session.connect();
    return () => {
      sessionRef.current = null;
      session.disconnect('unmounted');
    };
  }, [signalUrl, deviceId, accessCode, addRecent, revealToolbar]);

  // 订阅网关 AI 事件（会话 ID 对齐后）；仅在已连接时开启。
  useEffect(() => {
    if (!gatewaySessionId || phase !== 'connected') return;
    const controller = new AbortController();
    void subscribeSessionEvents({
      baseUrl: defaultGatewayUrl(),
      token: gatewayToken(),
      sessionId: gatewaySessionId,
      signal: controller.signal,
      onEvent: (event) => setAi((previous) => applyGatewayEvent(previous, event)),
    });
    return () => controller.abort();
  }, [gatewaySessionId, phase]);

  // 全屏状态同步。
  useEffect(() => {
    const handler = () => setFullscreen(Boolean(document.fullscreenElement));
    document.addEventListener('fullscreenchange', handler);
    return () => document.removeEventListener('fullscreenchange', handler);
  }, []);

  useEffect(
    () => () => {
      if (toolbarTimer.current !== null) window.clearTimeout(toolbarTimer.current);
      if (moveFrame.current !== null) cancelAnimationFrame(moveFrame.current);
    },
    [],
  );

  const toggleFullscreen = useCallback(() => {
    const page = pageRef.current;
    if (!page) return;
    if (document.fullscreenElement) {
      void document.exitFullscreen();
    } else {
      void page.requestFullscreen().catch(() => undefined);
    }
  }, []);

  // 快捷键：Ctrl+Alt+F 切换全屏（与方案 7.4.2 一致）。
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey && event.altKey && event.code === 'KeyF') {
        event.preventDefault();
        event.stopPropagation();
        toggleFullscreen();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [toggleFullscreen]);

  // 滚轮需要非 passive 监听才能 preventDefault。
  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    const onWheel = (event: WheelEvent) => {
      if (phase !== 'connected') return;
      event.preventDefault();
      const factor = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 400 : 1;
      sessionRef.current?.sendInput({
        pointerWheel: inputProto.PointerWheel.fromPartial({
          dx: event.deltaX * factor,
          dy: event.deltaY * factor,
        }),
      });
    };
    video.addEventListener('wheel', onWheel, { passive: false });
    return () => video.removeEventListener('wheel', onWheel);
  }, [phase]);

  const queuePointerMove = (video: HTMLVideoElement, clientX: number, clientY: number) => {
    const point = normalizedPoint(video, clientX, clientY);
    if (!point) return;
    pendingPoint.current = point;
    if (moveFrame.current !== null) return;
    moveFrame.current = requestAnimationFrame(() => {
      moveFrame.current = null;
      const pending = pendingPoint.current;
      pendingPoint.current = null;
      if (pending) {
        sessionRef.current?.sendInput({ pointerMove: inputProto.PointerMove.fromPartial(pending) });
      }
    });
  };

  const handlePointerMove = (event: ReactPointerEvent<HTMLVideoElement>) => {
    if (phase !== 'connected') return;
    queuePointerMove(event.currentTarget, event.clientX, event.clientY);
  };

  const handlePointerDown = (event: ReactPointerEvent<HTMLVideoElement>) => {
    if (phase !== 'connected' || failure) return;
    const video = event.currentTarget;
    event.preventDefault();
    try {
      video.setPointerCapture(event.pointerId);
    } catch {
      // 指针捕获失败不影响后续事件。
    }
    inputRef.current?.focus({ preventScroll: true });
    const point = normalizedPoint(video, event.clientX, event.clientY);
    const session = sessionRef.current;
    if (!point || !session) return;
    session.sendInput({ pointerMove: inputProto.PointerMove.fromPartial(point) });
    session.sendInput({
      pointerButton: inputProto.PointerButtonEvent.fromPartial({
        button: pointerButtonFromEvent(event.button),
        pressed: true,
      }),
    });
  };

  const handlePointerUp = (event: ReactPointerEvent<HTMLVideoElement>) => {
    if (phase !== 'connected') return;
    const video = event.currentTarget;
    event.preventDefault();
    try {
      video.releasePointerCapture(event.pointerId);
    } catch {
      // 指针可能已被系统释放。
    }
    const point = normalizedPoint(video, event.clientX, event.clientY);
    const session = sessionRef.current;
    if (!session) return;
    if (point) session.sendInput({ pointerMove: inputProto.PointerMove.fromPartial(point) });
    session.sendInput({
      pointerButton: inputProto.PointerButtonEvent.fromPartial({
        button: pointerButtonFromEvent(event.button),
        pressed: false,
      }),
    });
  };

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (phase !== 'connected') return;
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (!isSpecialKey(event.nativeEvent)) return;
    const code = keyCodeFromEvent(event.code);
    if (code === undefined) return;
    event.preventDefault();
    sessionRef.current?.sendInput({ key: inputProto.KeyEvent.fromPartial({ code, pressed: true }) });
  };

  const handleKeyUp = (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (phase !== 'connected') return;
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (!isSpecialKey(event.nativeEvent)) return;
    const code = keyCodeFromEvent(event.code);
    if (code === undefined) return;
    event.preventDefault();
    sessionRef.current?.sendInput({ key: inputProto.KeyEvent.fromPartial({ code, pressed: false }) });
  };

  const handleInput = (event: FormEvent<HTMLTextAreaElement>) => {
    if (phase !== 'connected' || composingRef.current) return;
    const target = event.currentTarget;
    const value = target.value;
    if (!value) return;
    target.value = '';
    sessionRef.current?.sendInput({ textInput: inputProto.TextInput.fromPartial({ text: value }) });
  };

  const handleCompositionStart = () => {
    composingRef.current = true;
  };

  const handleCompositionEnd = (event: ReactCompositionEvent<HTMLTextAreaElement>) => {
    composingRef.current = false;
    const target = event.currentTarget;
    target.value = '';
    if (event.data && phase === 'connected') {
      sessionRef.current?.sendInput({ textInput: inputProto.TextInput.fromPartial({ text: event.data }) });
    }
  };

  const handleQualityChange = (value: string) => {
    const preset = Number(value);
    setQuality(preset);
    sessionRef.current?.setQuality(preset);
  };

  const handleDisconnect = () => {
    sessionRef.current?.disconnect('user');
    onExit();
  };

  const progressItems = useMemo<TimelineItem[]>(() => {
    const findingDone = phase !== 'finding';
    const establishedDone = phase === 'connected';
    return [
      {
        id: 'finding',
        title: t('session.phaseFinding'),
        status: findingDone ? 'success' : 'active',
      },
      {
        id: 'establishing',
        title: t('session.phaseEstablishing'),
        status: establishedDone ? 'success' : phase === 'establishing' ? 'active' : 'pending',
      },
      {
        id: 'connected',
        title: t('session.phaseConnected'),
        status: establishedDone ? 'success' : 'pending',
      },
    ];
  }, [phase]);

  const qualityOptions = [
    { value: transportData.QualityPreset.QUALITY_PRESET_AUTO, key: 'quality.auto' },
    { value: transportData.QualityPreset.QUALITY_PRESET_SMOOTH, key: 'quality.smooth' },
    { value: transportData.QualityPreset.QUALITY_PRESET_HD, key: 'quality.hd' },
    { value: transportData.QualityPreset.QUALITY_PRESET_ORIGINAL, key: 'quality.original' },
  ];

  const rtt = stats.rttMs === null ? t('session.rttUnknown') : Math.round(stats.rttMs);
  const jitter = stats.jitterMs === null ? t('session.rttUnknown') : stats.jitterMs.toFixed(1);
  const loss = stats.lossPct === null ? t('session.rttUnknown') : `${stats.lossPct.toFixed(1)}%`;
  const candidateType = stats.candidateType ?? t('session.rttUnknown');
  const statsText = t('session.stats', {
    fps: Math.round(stats.fps),
    width: stats.width,
    height: stats.height,
    bitrate: Math.round(stats.bitrateKbps),
    rtt,
    jitter,
    loss,
    candidateType,
  });

  const failureTitle = failure?.kind === 'ended' ? t('session.endedTitle') : t('session.retryFailedTitle');
  const failureDescription =
    failure?.kind === 'ended' ? t('session.endedDescription') : failure ? errorMessage(failure.code) : '';

  return (
    <div
      ref={pageRef}
      className="relative h-screen w-screen overflow-hidden bg-black"
      onPointerMove={() => {
        if (phase === 'connected') revealToolbar();
      }}
    >
      <video
        ref={videoRef}
        aria-label={t('session.videoLabel')}
        className="h-full w-full touch-none select-none bg-black object-contain"
        autoPlay
        playsInline
        onPointerMove={handlePointerMove}
        onPointerDown={handlePointerDown}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
        onContextMenu={(event) => event.preventDefault()}
      />
      <textarea
        ref={inputRef}
        aria-label={t('session.keyboardInput')}
        className="absolute left-0 top-0 z-20 h-px w-px resize-none border-0 bg-transparent p-0 opacity-0 outline-none"
        autoCapitalize="off"
        autoCorrect="off"
        spellCheck={false}
        onKeyDown={handleKeyDown}
        onKeyUp={handleKeyUp}
        onInput={handleInput}
        onCompositionStart={handleCompositionStart}
        onCompositionEnd={handleCompositionEnd}
      />

      {ai.visible && (
        <div className="absolute right-4 top-20 z-30 w-full max-w-sm">
          <AiCollabPanel
            state={ai.state}
            currentIntent={ai.currentIntent}
            steps={ai.steps}
            humanInControl={ai.humanInControl}
            handoff={ai.handoff}
          />
        </div>
      )}

      {phase === 'connected' && !failure && (
        <div className="pointer-events-none absolute inset-x-0 top-0 z-30 flex justify-center p-3">
          <div
            role="toolbar"
            aria-label={t('session.toolbar')}
            className={cn(
              'pointer-events-auto flex w-full max-w-5xl flex-wrap items-center gap-2 rounded-card border border-border bg-surface/95 px-3 py-2 shadow-2 backdrop-blur transition-opacity duration-[160ms] ease-standard',
              toolbarVisible ? 'opacity-100' : 'pointer-events-none opacity-0',
            )}
            onPointerEnter={revealToolbar}
            onPointerLeave={revealToolbar}
          >
            <Badge tone="success">{t('session.connected')}</Badge>
            {hostName && <span className="truncate text-sm font-medium text-text">{hostName}</span>}
            {stats.width > 0 && <span className="font-mono text-xs text-text-muted">{statsText}</span>}
            <div className="ml-auto flex items-center gap-2">
              <select
                aria-label={t('session.quality')}
                value={quality}
                onChange={(event) => handleQualityChange(event.target.value)}
                className="h-8 cursor-pointer rounded-control border border-border bg-surface px-2 text-xs text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                {qualityOptions.map((option) => (
                  <option key={option.value} value={option.value}>
                    {t(option.key)}
                  </option>
                ))}
              </select>
              <Button variant="secondary" size="sm" onClick={toggleFullscreen}>
                {fullscreen ? t('session.exitFullscreen') : t('session.fullscreen')}
              </Button>
              <Button variant="danger" size="sm" onClick={handleDisconnect}>
                {t('session.disconnect')}
              </Button>
            </div>
          </div>
        </div>
      )}

      {phase !== 'connected' && !failure && (
        <div className="absolute inset-0 z-30 flex items-center justify-center bg-black/70 p-4">
          <div className="w-full max-w-sm rounded-card border border-border bg-surface p-6 shadow-3">
            <div className="mb-4 flex items-center gap-3">
              <span
                aria-hidden="true"
                className="size-4 animate-spin rounded-full border-2 border-primary border-t-transparent"
              />
              <h1 className="text-xl font-semibold text-text">{t('session.connectingTitle')}</h1>
            </div>
            <Timeline label={t('session.progressLabel')} items={progressItems} />
          </div>
        </div>
      )}

      {failure && (
        <div className="absolute inset-0 z-40 flex items-center justify-center bg-black/70 p-4">
          <Card className="w-full max-w-sm" title={failureTitle} description={failureDescription}>
            <div className="flex flex-wrap justify-end gap-2">
              <Button variant="secondary" onClick={onExit}>
                {t('session.back')}
              </Button>
              {onRetry && <Button onClick={onRetry}>{t('session.retry')}</Button>}
            </div>
          </Card>
        </div>
      )}
    </div>
  );
}
