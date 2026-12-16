// Les erreurs du serveur (texte court en anglais), dans la langue de l'interface.
import { t } from '@strata/ui';
import { ApiError } from './api';

export function friendly(e: unknown): string {
  if (e instanceof ApiError && e.status === 0) return t('The server does not answer');
  const m = ((e as Error)?.message ?? String(e)).trim();
  const by = /^ID (\d+) already taken by (.*)$/.exec(m);
  if (by) return t('ID {id} already taken by {who}', { id: by[1], who: by[2] });
  const id = /^ID (\d+) already taken$/.exec(m);
  if (id) return t('ID {id} already taken', { id: id[1] });
  const out = /^ID (\d+) out of 1-254$/.exec(m);
  if (out) return t('ID {id} out of 1-254', { id: out[1] });
  const bad = /^bad (address|MAC) (.*)$/.exec(m);
  if (bad) return `${t(bad[1] === 'MAC' ? 'Bad MAC' : 'Bad address')} ${bad[2]}`;
  const used = /^(\S+) already used by (.*)$/.exec(m);
  if (used) return t('{ip} already used by {who}', { ip: used[1], who: used[2] });
  const notMc = /^(\S+) is not (a multicast group|an IPv4 address)$/.exec(m);
  if (notMc) return `${t('Bad address')} ${notMc[1]}`;
  const port = /^port (\d+) out of 1-65535$/.exec(m);
  if (port) return `${t('Bad port')} ${port[1]}`;
  const both = /^(\S+) on both A and B$/.exec(m);
  if (both) return t('{a} on both A and B', { a: both[1] });
  const s = t(m);
  return s.charAt(0).toUpperCase() + s.slice(1);
}
