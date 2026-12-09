// Strata Network : les équipements, les switchs, la topologie et le plan multicast, derrière le Core.
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '@strata/ui/styles.css';
import './network.css';
import { ContextMenuHost, DialogHost, Toasts, addTranslations, installEscape, installTooltips } from '@strata/ui';
import { fr } from './fr';
import { App } from './App';

addTranslations('fr', fr);
installTooltips();
installEscape();

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
    <Toasts />
    <DialogHost />
    <ContextMenuHost />
  </StrictMode>,
);
