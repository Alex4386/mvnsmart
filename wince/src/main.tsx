import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { codeFromHash } from './gps/remote-code';
import { SenderPage } from './gps/SenderPage';
import { App } from './shell/App';
import { ShellController } from './shell/controller';
import './styles.css';

const root = createRoot(document.getElementById('app')!);
const sendCode = codeFromHash(location.hash);

if (sendCode) {
  // A remote GPS link: this device only sends its position; no emulator is loaded.
  root.render(
    <StrictMode>
      <SenderPage code={sendCode} />
    </StrictMode>,
  );
} else {
  // One controller per page, outside React: StrictMode re-runs effects, and the canvas can be transferred only once.
  const ctrl = new ShellController();
  window.addEventListener('pagehide', (e) => {
    if (!e.persisted) ctrl.dispose();
  });
  root.render(
    <StrictMode>
      <App ctrl={ctrl} />
    </StrictMode>,
  );
}
