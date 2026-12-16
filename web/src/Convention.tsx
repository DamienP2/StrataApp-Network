// La convention d'adressage multicast tenue par Network, montrée dans les réglages du Core
// (Réglages › Network › Convention multicast, cette page en cadre : `/?p=cv&embed=1`). Le motif en
// tête, le préfixe, la plage des ID et l'ID du Core, E par essence, R par réseau, le port par norme ;
// l'aperçu d'un flux d'un émetteur. Enregistrer avec des adresses qui changent : leur nombre par
// émetteur, puis confirmation. Le Core la suit pour ses flux envoyés (prévenu à chaque changement).
import { useEffect, useState, type ReactNode } from 'react';
import { Dot, Dropdown, NumberField, SaveBar, confirmDialog, t, tn, toast } from '@strata/ui';
import { api } from './api';
import { PARTS, address, badFields, issues, portOf, sameConvention, secondBytes } from './convention';
import { friendly } from './errors';
import type { Convention } from './types';

const PART_NAME: Record<number, string> = { 20: 'Video', 22: 'JPEG XS video', 30: 'PCM audio', 31: 'AES3 audio', 40: 'ANC', 41: 'Metadata', 43: 'Subtitles' };

interface ConvEmitter {
  key: string;
  name: string;
  id: number;
  core: boolean;
  flows: { n: number; name: string; video: number | null; audio: number | null }[];
}

interface ConvView {
  convention: Convention;
  held: boolean;
  emitters: ConvEmitter[];
}

function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className="nw-cv-row">
      <span>{label}</span>
      <div>{children}</div>
    </div>
  );
}

function CvCard({ title, children, rows = true }: { title: ReactNode; children: ReactNode; rows?: boolean }) {
  return (
    <section className="nw-cv-card">
      <header>{title}</header>
      {rows ? <div className="nw-cv-rows">{children}</div> : children}
    </section>
  );
}

const Net = ({ n }: { n: 'a' | 'b' }) => (
  <span className="nw-cv-ab">
    <i className={n === 'a' ? 'r' : 'b'} />
    {n.toUpperCase()}
  </span>
);

export function ConventionPage() {
  const [view, setView] = useState<ConvView | null>(null);
  const [draft, setDraft] = useState<Convention | null>(null);
  const [saving, setSaving] = useState(false);
  const [ex, setEx] = useState('');
  const load = () =>
    api<ConvView>('GET', '/api/convention')
      .then(setView)
      .catch((e) => toast(friendly(e), 'error'));
  useEffect(() => {
    void load();
  }, []);
  if (!view) return null;
  const saved = view.convention;
  const c = draft ?? saved;
  const dirty = !!draft && !sameConvention(draft, saved);
  const bad = issues(c);
  const wrong = badFields(c);
  const set = (f: (x: Convention) => void) => {
    const next = structuredClone(c);
    f(next);
    setDraft(next);
  };

  const apply = async () => {
    setSaving(true);
    try {
      await api('POST', '/api/convention', { convention: c });
      setDraft(null);
      await load();
    } catch (e) {
      toast(friendly(e), 'error');
    } finally {
      setSaving(false);
    }
  };
  const save = async () => {
    if (bad.length || saving) return;
    setSaving(true);
    let moved: { name: string; moved: number }[];
    try {
      moved = (await api<{ emitters: { name: string; moved: number }[] }>('POST', '/api/convention', { convention: c, dry: true })).emitters;
    } catch (e) {
      toast(friendly(e), 'error');
      setSaving(false);
      return;
    }
    setSaving(false);
    if (moved.length) {
      const total = moved.reduce((x, m) => x + m.moved, 0);
      const ok = await confirmDialog({
        title: t('Reassign the addresses?'),
        message: (
          <div className="nw-cv-ask">
            <p className="nw-muted">{tn(total, '{n} address changes', '{n} addresses change')}</p>
            <table>
              <tbody>
                {moved.map((m) => (
                  <tr key={m.name}>
                    <td>{m.name}</td>
                    <td className="nw-mono">{m.moved}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ),
        confirm: t('Reassign'),
      });
      if (!ok) return;
    }
    await apply();
  };

  const num = (key: string, v: number, was: number, on: (x: number) => void, min: number, max: number, step = 1) => (
    <NumberField className={`nw-cv-num${wrong.has(key) ? ' bad' : v !== was ? ' chg' : ''}`} value={v} min={min} max={max} step={step} onChange={(x) => on(Math.round(x))} />
  );
  const seg = (v: ReactNode, label: string) => (
    <span className="nw-cv-seg">
      <b>{v}</b>
      <small>{label}</small>
    </span>
  );
  const octets = secondBytes(c);
  const octetsWas = secondBytes(saved);
  const list = view.emitters.filter((e) => e.flows.length);
  const e = list.find((x) => x.key === ex) ?? list.find((x) => !x.core) ?? list[0];
  const flow = e?.flows[0];
  const id = e ? (e.core ? c.core : e.id) : c.ids[0];
  const idWas = e ? (e.core ? saved.core : e.id) : saved.ids[0];
  const n = flow?.n ?? 1;
  const slots: [string, number, number][] = [
    ['Video', flow?.video ?? 20, n],
    ['Audio 1', flow?.audio ?? 30, 2 * n - 1],
    ['Audio 2', flow?.audio ?? 30, 2 * n],
    ['ANC', 40, n],
  ];
  return (
    <div className="nw-cv">
      <div className="nw-cv-pattern">
        {seg(c.prefix, t('Prefix'))}
        <i>.</i>
        {seg('E', t('Essence'))}
        {seg('R', t('Network'))}
        <i>.</i>
        {seg('ID', t('Device'))}
        <i>.</i>
        {seg('F', t('Flow'))}
        <span className="nw-sp" />
        {bad.length ? (
          <span className="nw-cv-bad">
            <Dot tone="bad" />
            {bad.map((x) => t(x)).join(' · ')}
          </span>
        ) : (
          <span className="nw-cv-oct">
            <small>{t('Second byte')}</small>
            {octets.map((x, i) => (
              <span key={i} className={`nw-cv-tag${x !== octetsWas[i] ? ' chg' : ''}`}>
                {x}
              </span>
            ))}
          </span>
        )}
      </div>
      <div className="nw-cv-grid">
        <div className="nw-cv-col">
          <CvCard title={t('Address')}>
            <Row label={t('Prefix')}>{num('prefix', c.prefix, saved.prefix, (x) => set((d) => void (d.prefix = x)), 224, 239)}</Row>
            <Row label={t('Device IDs')}>
              <span className="nw-cv-range">
                {num('ids.0', c.ids[0], saved.ids[0], (x) => set((d) => void (d.ids[0] = x)), 1, 254)}
                <span className="nw-muted">–</span>
                {num('ids.1', c.ids[1], saved.ids[1], (x) => set((d) => void (d.ids[1] = x)), 1, 254)}
              </span>
            </Row>
            <Row label={t('Core ID')}>{num('core', c.core, saved.core, (x) => set((d) => void (d.core = x)), 1, 254)}</Row>
          </CvCard>
          <CvCard title={`${t('Essences')} · E`}>
            <Row label={t('Video')}>{num('e.video', c.e.video, saved.e.video, (x) => set((d) => void (d.e.video = x)), 1, 9)}</Row>
            <Row label={t('Audio')}>{num('e.audio', c.e.audio, saved.e.audio, (x) => set((d) => void (d.e.audio = x)), 1, 9)}</Row>
            <Row label={t('Data')}>{num('e.data', c.e.data, saved.e.data, (x) => set((d) => void (d.e.data = x)), 1, 9)}</Row>
          </CvCard>
          <CvCard title={`${t('Networks')} · R`}>
            <Row label={<Net n="a" />}>{num('r.a', c.r.a, saved.r.a, (x) => set((d) => void (d.r.a = x)), 0, 9)}</Row>
            <Row label={<Net n="b" />}>{num('r.b', c.r.b, saved.r.b, (x) => set((d) => void (d.r.b = x)), 0, 9)}</Row>
          </CvCard>
        </div>
        <div className="nw-cv-col">
          <CvCard
            rows={false}
            title={
              <>
                {t('Preview')}
                <span className="nw-sp" />
                {list.length > 0 && e && (
                  <span className="nw-cv-pick">
                    <Dropdown value={e.key} options={list.map((x) => ({ value: x.key, label: `${x.core ? c.core : x.id} · ${x.name}` }))} onChange={setEx} />
                  </span>
                )}
              </>
            }
          >
            <table className="nw-cv-prev">
              <thead>
                <tr>
                  <th />
                  <th>
                    <Net n="a" />
                  </th>
                  <th>
                    <Net n="b" />
                  </th>
                  <th>{t('Port')}</th>
                </tr>
              </thead>
              <tbody>
                {slots.map(([label, p, f]) => {
                  const at = (x: Convention, i: number, net: 'a' | 'b') => address(x, p, net, i, f) ?? '—';
                  const cell = (now: string, was: string) => <td className={`nw-mono${now !== was ? ' chg' : ''}`}>{now}</td>;
                  return (
                    <tr key={label}>
                      <td>{t(label)}</td>
                      {cell(at(c, id, 'a'), at(saved, idWas, 'a'))}
                      {cell(at(c, id, 'b'), at(saved, idWas, 'b'))}
                      {cell(String(portOf(c, p)), String(portOf(saved, p)))}
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </CvCard>
          <CvCard title={t('Ports')}>
            {PARTS.map((p) => (
              <Row
                key={p}
                label={
                  <>
                    <span className="nw-cv-tag">2110-{p}</span>
                    {t(PART_NAME[p])}
                  </>
                }
              >
                {num(`ports.${p}`, portOf(c, p), portOf(saved, p), (x) => set((d) => void (d.ports[String(p)] = x)), 1024, 65535, 1000)}
              </Row>
            ))}
          </CvCard>
        </div>
      </div>
      <SaveBar dirty={dirty} saving={saving} onSave={() => void save()} onDiscard={() => setDraft(null)} />
    </div>
  );
}
