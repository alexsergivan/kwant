import React from 'react';
import ReactDOM from 'react-dom/client';
import { App } from './Shell';
import { SandboxViewer } from './components/SandboxViewer';
import { AuthGate } from './components/AuthGate';
import { AppErrorBoundary } from './components/AppErrorBoundary';
import { installFileDropGuard } from './dragPreview';
import { captureInstallPrompt, registerServiceWorker, trackAppHeight } from './pwa';
import { watchAppearance } from './appearance';
import { setFirstVersion } from './whatsNew';
import { startLanguage } from './language';
import './styles/fonts.css';
import './styles/generated/look.css';
import './styles/modern.css';
import './styles/layers.css';
import './styles/stream.css';
import './styles/needsYou.css';
import './styles/ideas.css';
import './styles/ideaShell.css';
import './styles/devStatus.css';
import './styles/devMap.css';
import './styles/tickets.css';
import './styles/telegram.css';
import './styles/showOnce.css';
import './styles/memoryTidy.css';
import './styles/placeChip.css';
import './styles/spaceMove.css';
import './styles/lifeSheet.css';
import './styles/gettingStarted.css';
import './styles/dropLayer.css';
import './styles/statusBar.css';
import './styles/workPath.css';
import './styles/messages.css';
import './styles/plugins.css';
import './styles/headerFit.css';

watchAppearance();
// "New" stickers wait until the space says which version this install started at (#1802).
setFirstVersion(null);
void startLanguage();
registerServiceWorker();
captureInstallPrompt();
trackAppHeight();
// A file dropped outside a chat never opens in place of kwant (browser, Mac and Windows apps).
installFileDropGuard(window);

const sandboxMatch = window.location.pathname.match(/^\/sandbox\/([^/]+)\/?$/);

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <AppErrorBoundary full>
      <AuthGate>
        {sandboxMatch ? <SandboxViewer teamId={decodeURIComponent(sandboxMatch[1])} /> : <App />}
      </AuthGate>
    </AppErrorBoundary>
  </React.StrictMode>,
);
