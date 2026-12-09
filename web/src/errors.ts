// Les erreurs du serveur (texte court en anglais), dans la langue de l'interface.
import { t } from '@strata/ui';
import { ApiError } from './api';

export function friendly(e: unknown): string {
  if (e instanceof ApiError && e.status === 0) return t('The server does not answer');
  const m = ((e as Error)?.message ?? String(e)).trim();
  const id = /^ID (\d+) already taken$/.exec(m);
  if (id) return t('ID {id} already taken', { id: id[1] });
  const out = /^ID (\d+) out of 1-254$/.exec(m);
  if (out) return t('ID {id} out of 1-254', { id: out[1] });
  const bad = /^bad (address|MAC) (.*)$/.exec(m);
  if (bad) return `${t(bad[1] === 'MAC' ? 'Bad MAC' : 'Bad address')} ${bad[2]}`;
  const s = t(m);
  return s.charAt(0).toUpperCase() + s.slice(1);
}
