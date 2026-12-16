// Maquette seulement : deux propositions pour le plan d'un émetteur, sans défilement horizontal.
// 1. « A/B empilés » : une colonne par essence, l'adresse A au-dessus de B, le port une fois.
// 2. « Une ligne par essence » : Flux · Nom sur plusieurs lignes, Essence (norme), A, B, Port.
// Adresses et port toujours saisis en place (clic), comme dans l'appli.
import { Fragment, useEffect, useState, type ReactNode } from 'react';
import { Pencil } from 'lucide-react';
import { t } from '@strata/ui';
import { ESS_LABEL, essOf, handOf, type EssKey, type HandField } from '../../src/plan';
import type { Ess, Flow } from '../../src/types';
import { Dot, NetDot, PART_NAME } from '../../src/ui';
import { NameInput } from './Multicast';

const DEF: Record<EssKey, number> = { video: 20, audio1: 30, audio2: 30, anc: 40 };

const tip = (r: Ess) =>
  [`2110-${r.part} · ${t(PART_NAME[r.part] ?? '')}`, `A ${r.a ?? '—'}:${r.port}`, `B ${r.b ?? '—'}:${r.port}`, r.usedBy.length ? `${t('Used by')} : ${r.usedBy.join(', ')}` : '', r.seen ? t('Seen') : '']
    .filter(Boolean)
    .join('\n');

/** Une valeur saisie en place : un clic l'ouvre, Entrée ou la sortie l'enregistre. */
function Ed({ value, cls, onSave }: { value: string; cls: string; onSave?: (v: string) => Promise<boolean> }) {
  const [open, setOpen] = useState(false);
  const [pend, setPend] = useState<string | null>(null);
  useEffect(() => setPend(null), [value]);
  const v = pend ?? value;
  if (open)
    return (
      <NameInput
        className={`nw-inl ${cls}`}
        value={v}
        placeholder="—"
        onDone={(x) => {
          setOpen(false);
          if (x === null || x === v || !onSave) return;
          setPend(x);
          void onSave(x).then((ok) => !ok && setPend(null));
        }}
      />
    );
  return (
    <span className={onSave ? 'nw-ed' : undefined} onClick={onSave ? () => setOpen(true) : undefined}>
      {v || '—'}
    </span>
  );
}

type Save = (field: HandField, v: string) => Promise<boolean>;

/** Une essence en deux lignes : A et son port, puis B. */
function Stack({ k, r, onSave }: { k: EssKey; r: Ess | null; onSave?: Save }) {
  if (!r) return <td className="nw-l" />;
  const hand = handOf(r);
  const sv = (f: HandField) => (onSave ? (v: string) => onSave(f, v) : undefined);
  return (
    <td className="nw-l nw-mono mq-stack" title={tip(r)}>
      <div>
        <NetDot net="a" />
        <Ed value={r.a ?? ''} cls="nw-ipin" onSave={sv('a')} />
        <span className="nw-port">
          :<Ed value={String(r.port)} cls="nw-portin" onSave={sv('port')} />
        </span>
        {r.part !== DEF[k] && <small className="nw-pn">{r.part}</small>}
        {hand.length > 0 && <Pencil size={10} className="nw-manual" />}
      </div>
      <div>
        <NetDot net="b" />
        <Ed value={r.b ?? ''} cls="nw-ipin" onSave={sv('b')} />
        {r.seen && <Dot tone="ok" />}
      </div>
    </td>
  );
}

interface Common {
  flows: Flow[];
  keys: readonly EssKey[];
  manage: boolean;
  /** La case du nom (saisie en place comme dans l'appli), sur `span` lignes. */
  name: (f: Flow, span?: number) => ReactNode;
  /** La case du menu d'un flux, sur `span` lignes. */
  menu: (f: Flow, span?: number) => ReactNode;
  onAddr: (n: number, k: EssKey, field: HandField, v: string) => Promise<boolean>;
}

/** Proposition 1 : une colonne par essence, A et B empilés. Le nom prend la place qui reste. */
export function StackTable({ flows, keys, manage, name, menu, onAddr }: Common) {
  return (
    <div className="nw-card">
      <table className="nw-plan nw-fixed mq-full">
        <colgroup>
          <col style={{ width: 60 }} />
          <col />
          {keys.map((k) => (
            <col key={k} style={{ width: keys.length > 2 ? 158 : 200 }} />
          ))}
          {manage && <col style={{ width: 36 }} />}
        </colgroup>
        <thead>
          <tr>
            <th>{t('Flow')}</th>
            <th>{t('Name')}</th>
            {keys.map((k) => (
              <th key={k} className="nw-ess nw-l">
                {t(ESS_LABEL[k])}
              </th>
            ))}
            {manage && <th className="nw-act" />}
          </tr>
        </thead>
        <tbody>
          {flows.map((f) => (
            <tr key={f.n}>
              <td className="nw-mono nw-t2">{f.n}</td>
              {name(f)}
              {keys.map((k) => (
                <Stack key={k} k={k} r={essOf(f, k)} onSave={manage ? (field, v) => onAddr(f.n, k, field, v) : undefined} />
              ))}
              {manage && menu(f)}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Proposition 2 : une ligne par essence, le flux et son nom sur toutes ses lignes. */
export function RowsTable({ flows, keys, manage, name, menu, onAddr }: Common) {
  return (
    <div className="nw-card">
      <table className="nw-plan nw-fixed mq-full mq-rows">
        <colgroup>
          <col style={{ width: 60 }} />
          <col />
          <col style={{ width: 104 }} />
          <col style={{ width: 128 }} />
          <col style={{ width: 128 }} />
          <col style={{ width: 72 }} />
          {manage && <col style={{ width: 36 }} />}
        </colgroup>
        <thead>
          <tr>
            <th>{t('Flow')}</th>
            <th>{t('Name')}</th>
            <th className="nw-l">Essence</th>
            <th>
              <span className="nw-ab">
                <NetDot net="a" />A
              </span>
            </th>
            <th>
              <span className="nw-ab">
                <NetDot net="b" />B
              </span>
            </th>
            <th>Port</th>
            {manage && <th className="nw-act" />}
          </tr>
        </thead>
        <tbody>
          {flows.map((f) => {
            const ess = keys.map((k) => [k, essOf(f, k)] as const).filter((x): x is readonly [EssKey, Ess] => !!x[1]);
            const span = Math.max(1, ess.length);
            const save = (k: EssKey, field: HandField) => (manage ? (v: string) => onAddr(f.n, k, field, v) : undefined);
            return (
              <Fragment key={f.n}>
                {(ess.length ? ess : [null]).map((x, i) => (
                  <tr key={x ? x[0] : 'none'} className={i === 0 ? 'mq-first' : 'mq-next'}>
                    {i === 0 && (
                      <td rowSpan={span} className="nw-mono nw-t2 mq-top">
                        {f.n}
                      </td>
                    )}
                    {i === 0 && name(f, span)}
                    {x ? (
                      <>
                        <td className="nw-l mq-ess" title={tip(x[1])}>
                          {t(ESS_LABEL[x[0]])}
                          {x[1].part !== DEF[x[0]] && <small className="nw-pn">{x[1].part}</small>}
                          {handOf(x[1]).length > 0 && <Pencil size={10} className="nw-manual" />}
                        </td>
                        <td className="nw-mono">
                          <Ed value={x[1].a ?? ''} cls="nw-ipin" onSave={save(x[0], 'a')} />
                        </td>
                        <td className="nw-mono">
                          <Ed value={x[1].b ?? ''} cls="nw-ipin" onSave={save(x[0], 'b')} />
                          {x[1].seen && <Dot tone="ok" />}
                        </td>
                        <td className="nw-mono nw-port">
                          <Ed value={String(x[1].port)} cls="nw-portin" onSave={save(x[0], 'port')} />
                        </td>
                      </>
                    ) : (
                      <td colSpan={4} className="nw-l nw-muted">
                        —
                      </td>
                    )}
                    {manage && i === 0 && menu(f, span)}
                  </tr>
                ))}
              </Fragment>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
