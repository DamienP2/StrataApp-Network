// Le choix d'un équipement : un champ où l'on tape, qui cherche dans le nom, la MAC, les IP, le
// constructeur, le type et l'ID 2110 (search.ts), les résultats classés, la partie trouvée
// surlignée ; flèches, Entrée, Échap. Chaque résultat : nom, MAC, IP et constructeur sur une ligne.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import { Check, Search } from 'lucide-react';
import { pieces, search, type Found, type Hits } from './search';
import type { PickItem } from './types';
import { kindName } from './ui';

export type { PickItem };

function Marked({ text, at }: { text: string; at?: [number, number][] }) {
  return (
    <>
      {pieces(text, at).map((p, k) =>
        p.on ? (
          <mark key={k} className="nw-hl">
            {p.t}
          </mark>
        ) : (
          p.t
        ),
      )}
    </>
  );
}

/** La ligne discrète : MAC, IP (celle trouvée, sinon la première), constructeur, ID trouvé. */
function Meta({ x, hits }: { x: PickItem; hits: Hits }) {
  const k = x.ips.findIndex((_, i) => hits[`ip${i}`]);
  const ip = k >= 0 ? x.ips[k] : x.ip;
  const parts: [string, [number, number][] | undefined][] = [
    [x.mac, hits.mac],
    [ip, k >= 0 ? hits[`ip${k}`] : undefined],
    [x.vendor, hits.vendor],
  ];
  if (hits.kind) parts.push([kindName(x.kind), hits.kind]);
  if (hits.id) parts.push([`ID ${x.id2110}`, hits.id.map(([a, b]) => [a + 3, b + 3])]);
  const shown = parts.filter(([t]) => t);
  if (!shown.length) return null;
  return (
    <span className="nw-pick-meta">
      {shown.map(([t, at], i) => (
        <span key={i}>
          {i > 0 && ' · '}
          <Marked text={t} at={at} />
        </span>
      ))}
    </span>
  );
}

export function DevicePick({ value, items, onChange, empty = '—', autoFocus }: { value: string; items: PickItem[]; onChange: (id: string) => void; empty?: string; autoFocus?: boolean }) {
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState('');
  const [hover, setHover] = useState(0);
  const [pos, setPos] = useState<{ left: number; top: number; width: number; up: boolean } | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const findable = useMemo(() => items.map((x) => ({ ...x, kind: kindName(x.kind), id2110: x.id2110 })), [items]);
  const list: Found<PickItem>[] = useMemo(() => search(findable, q).map((f) => ({ ...f, item: items.find((x) => x.id === f.item.id)! })), [findable, items, q]);
  const cur = items.find((x) => x.id === value);

  useLayoutEffect(() => {
    if (!open || !field.current) return;
    const r = field.current.getBoundingClientRect();
    const width = Math.max(r.width, 420);
    const up = r.bottom + 340 > innerHeight && r.top > innerHeight - r.bottom;
    setPos({ left: Math.max(8, Math.min(r.left, innerWidth - width - 8)), top: up ? r.top - 4 : r.bottom + 4, width, up });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const out = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node) && !field.current?.contains(e.target as Node)) setOpen(false);
    };
    // Échap ferme la liste, pas la fenêtre autour.
    const esc = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
      }
    };
    document.addEventListener('pointerdown', out, true);
    document.addEventListener('keydown', esc, true);
    return () => {
      document.removeEventListener('pointerdown', out, true);
      document.removeEventListener('keydown', esc, true);
    };
  }, [open]);

  useEffect(() => {
    box.current?.querySelector(`[data-i="${hover}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [hover, open]);

  const show = () => {
    setQ('');
    setHover(Math.max(0, items.findIndex((x) => x.id === value)));
    setOpen(true);
  };
  const choose = (x: PickItem | undefined) => {
    if (!x) return;
    onChange(x.id);
    setOpen(false);
  };
  const keys = (e: KeyboardEvent) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (!open) return show();
      const n = list.length;
      if (n) setHover((h) => (h + (e.key === 'ArrowDown' ? 1 : n - 1)) % n);
    } else if (e.key === 'Enter') {
      // Entrée choisit ; elle n'envoie pas la fenêtre.
      if (!open) return;
      e.preventDefault();
      choose(list[hover]?.item);
    } else if (e.key === 'Home' && open) {
      setHover(0);
    } else if (e.key === 'End' && open) {
      setHover(Math.max(0, list.length - 1));
    }
  };

  return (
    <>
      <span className={`nw-find ${open ? 'open' : ''}`}>
        <Search size={14} className="nw-find-ic" />
        <input
          ref={field}
          role="combobox"
          aria-expanded={open}
          aria-autocomplete="list"
          autoFocus={autoFocus}
          value={open ? q : (cur?.name ?? '')}
          placeholder={open ? (cur?.name ?? '') : items.length ? '' : empty}
          onFocus={() => !open && show()}
          onClick={() => !open && show()}
          onChange={(e) => {
            if (!open) setOpen(true);
            setQ(e.target.value);
            setHover(0);
          }}
          onKeyDown={keys}
        />
        {!open && cur && <Meta x={cur} hits={{}} />}
      </span>
      {open &&
        pos &&
        createPortal(
          <div
            ref={box}
            className={`st-dd-list nw-pick ${pos.up ? 'up' : ''}`}
            role="listbox"
            style={{ left: pos.left, width: pos.width, maxWidth: pos.width, ...(pos.up ? { bottom: innerHeight - pos.top } : { top: pos.top }) }}
          >
            {list.map(({ item: x, hits }, i) => (
              <div
                key={x.id}
                data-i={i}
                role="option"
                aria-selected={x.id === value}
                className={`st-dd-opt ${x.id === value ? 'on' : ''} ${i === hover ? 'hover' : ''}`}
                onPointerEnter={() => setHover(i)}
                onPointerDown={(e) => e.preventDefault()}
                onClick={() => choose(x)}
              >
                <span className="st-dd-check">{x.id === value && <Check size={13} />}</span>
                <span className="st-dd-text">
                  <Marked text={x.name} at={hits.name} />
                </span>
                <Meta x={x} hits={hits} />
              </div>
            ))}
            {!list.length && <div className="st-dd-empty">{items.length ? '—' : empty}</div>}
          </div>,
          document.body,
        )}
    </>
  );
}
