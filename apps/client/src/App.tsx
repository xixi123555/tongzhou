// remoteFuture 控制端应用外壳：首页与远程会话页之间的切换。
import { useState } from 'react';
import { HomePage } from './pages/HomePage';
import { SessionPage } from './pages/SessionPage';
import { TaskCenterPage } from './pages/TaskCenterPage';
import { ParentHelpPage } from './pages/ParentHelpPage';
import { ApprovalInboxPage } from './pages/ApprovalInboxPage';
import { ReplayPage } from './pages/ReplayPage';
import { resolveSignalUrl } from './lib/signalUrl';
import { useAppStore } from './store';

interface ActiveConnection {
  deviceId: string;
  accessCode: string;
  signalUrl: string;
}

export function App() {
  const signalUrlSetting = useAppStore((state) => state.signalUrl);
  const [connection, setConnection] = useState<ActiveConnection | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [view, setView] = useState<'home' | 'tasks' | 'parent' | 'approvals' | 'replay'>('home');
  const [replayTaskId, setReplayTaskId] = useState<string | null>(null);
  const signalUrl = resolveSignalUrl(signalUrlSetting);

  if (connection) {
    return (
      <SessionPage
        key={`${connection.deviceId}-${attempt}`}
        signalUrl={connection.signalUrl}
        deviceId={connection.deviceId}
        accessCode={connection.accessCode}
        onExit={() => setConnection(null)}
        onRetry={() => setAttempt((value) => value + 1)}
      />
    );
  }

  if (view === 'tasks') {
    return (
      <TaskCenterPage
        onBack={() => setView('home')}
        onOpenReplay={(taskId) => {
          setReplayTaskId(taskId);
          setView('replay');
        }}
      />
    );
  }

  if (view === 'replay' && replayTaskId) {
    return <ReplayPage taskId={replayTaskId} onBack={() => setView('tasks')} />;
  }

  if (view === 'parent') {
    return <ParentHelpPage onBack={() => setView('home')} />;
  }

  if (view === 'approvals') {
    return <ApprovalInboxPage onBack={() => setView('home')} />;
  }

  return (
    <HomePage
      onOpenTasks={() => setView('tasks')}
      onOpenParent={() => setView('parent')}
      onOpenApprovals={() => setView('approvals')}
      onConnect={(deviceId, accessCode) => {
        setAttempt((value) => value + 1);
        setConnection({ deviceId, accessCode, signalUrl });
      }}
    />
  );
}
