import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './shell/App';
import { ShellController } from './shell/controller';
import './styles.css';

// One controller per page, outside React: StrictMode re-runs effects, and the canvas can be transferred only once.
const ctrl = new ShellController();
window.addEventListener('pagehide', (e) => {
  if (!e.persisted) ctrl.dispose();
});

createRoot(document.getElementById('app')!).render(
  <StrictMode>
    <App ctrl={ctrl} />
  </StrictMode>,
);
