// La coquille de Network : la barre du haut (titre de la page au centre, heure, personne), le rail
// des quatre pages à gauche (Équipements, Switchs, Topologie, Multicast). `?p=cv&embed=1` : la
// convention multicast seule, montrée en cadre dans les réglages du Core.
import { useEffect, useState } from 'react';
import { Monitor, Network as NetIcon, Radio } from 'lucide-react';
import { TopBar, UserMenu, setLang, setTheme, t, useLang, type ThemePref } from '@strata/ui';
import { api } from './api';
import { ServerClock } from './clock';
import { ConventionPage } from './Convention';
import { Devices } from './Devices';
import { Multicast } from './Multicast';
import { setPrefUser } from './prefs';
import { Switches } from './Switches';
import { Topology } from './Topology';
import type { Me } from './types';
import { SwitchIcon } from './ui';

export type Page = 'eq' | 'sw' | 'tp' | 'mc';

const PAGES: [Page, string][] = [
  ['eq', 'Devices'],
  ['sw', 'Switches'],
  ['tp', 'Topology'],
  ['mc', 'Multicast'],
];

const KEY = 'network.page';

function stored(): Page {
  try {
    const q = new URLSearchParams(location.search).get('p') ?? localStorage.getItem(KEY);
    return PAGES.some(([p]) => p === q) ? (q as Page) : 'eq';
  } catch {
    return 'eq';
  }
}

export function App() {
  const [me, setMe] = useState<Me | null>(null);
  useEffect(() => {
    api<Me>('GET', '/api/me')
      .then((m) => {
        setLang(m.user.lang || 'fr');
        if (m.user.theme) setTheme(m.user.theme as ThemePref);
        setPrefUser(m.user.id || m.user.name);
        setMe(m);
      })
      .catch(() => setTimeout(() => location.reload(), 3000));
  }, []);
  if (!me) return null;
  // Une page des réglages, en cadre dans le Core (Réglages › Network) : elle seule.
  const q = new URLSearchParams(location.search);
  if (q.get('embed') === '1' && q.get('p') === 'cv')
    return (
      <div className="nw-embed">
        <ConventionPage />
      </div>
    );
  return <Main me={me} />;
}

/** Où ouvrir une page depuis une autre (la topologie vers un équipement ou un switch). */
export interface Goto {
  page: Page;
  device?: string;
  switch?: string;
}

function Main({ me }: { me: Me }) {
  useLang();
  const [page, setPage] = useState<Page>(stored);
  const [focus, setFocus] = useState<Goto | null>(null);
  const go = (g: Goto) => {
    setFocus(g);
    open(g.page);
  };
  const open = (p: Page) => {
    setPage(p);
    try {
      localStorage.setItem(KEY, p);
    } catch {
      /* rien */
    }
  };
  const icon = (p: Page) => (p === 'eq' ? <Monitor size={19} /> : p === 'sw' ? <SwitchIcon size={19} /> : p === 'tp' ? <NetIcon size={19} /> : <Radio size={19} />);
  return (
    <div className="nw-app">
      <TopBar
        module="Network"
        end={
          <>
            <ServerClock name={me.server} />
            <UserMenu name={me.user.display || me.user.name} role={me.user.admin ? t('Server administrator') : undefined} named onSignOut={() => (location.href = me.cockpit ? `${me.cockpit}?logout=1` : '/')} />
          </>
        }
      >
        <div className="nw-title">{t(PAGES.find(([p]) => p === page)![1])}</div>
      </TopBar>
      <div className="nw-body">
        <aside className="nw-rail">
          {PAGES.map(([p, label]) => (
            <button key={p} type="button" className={page === p ? 'on' : ''} title={t(label)} aria-label={t(label)} onClick={() => open(p)}>
              {icon(p)}
            </button>
          ))}
        </aside>
        <main className="nw-main">
          {page === 'eq' && <Devices me={me} focus={focus?.page === 'eq' ? focus.device : undefined} />}
          {page === 'sw' && <Switches me={me} focus={focus?.page === 'sw' ? focus.switch : undefined} />}
          {page === 'tp' && <Topology onGo={go} />}
          {page === 'mc' && <Multicast me={me} />}
        </main>
      </div>
    </div>
  );
}
