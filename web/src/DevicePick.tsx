// Le choix d'un équipement : son nom, sa MAC et son IP de gestion (en mono, plus discrètes), avec
// une recherche sur les trois quand la liste est longue. Aux couleurs de la liste de @strata/ui.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import { Check, ChevronDown } from 'lucide-react';
import { t } from '@strata/ui';

export interface PickItem {
  id: string;
  name: string;
  mac: string;
  ip: string;
}

/** Les lignes qui contiennent ce texte (nom, MAC avec ou sans séparateurs, IP). */
export function matches(x: PickItem, q: string): boolean {
  const s = q.trim().toLowerCase();
  if (!s) return true;
  const bare = s.replace(/[:.-]/g, '');
  return x.name.toLowerCase().includes(s) || x.ip.includes(s) || x.mac.includes(s) || (bare.length > 1 && x.mac.replace(/:/g, '').includes(bare));
}

function Meta({ x }: { x: PickItem }) {
  const parts = [x.mac, x.ip].filter(Boolean);
  if (!parts.length) return null;
  return <span className="nw-pick-meta">{parts.join(' · ')}</span>;
}

export function DevicePick({ value, items, onChange, placeholder = '—' }: { value: string; items: PickItem[]; onChange: (id: string) => void; placeholder?: string }) {
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState('');
  const [hover, setHover] = useState(0);
  const [pos, setPos] = useState<{ left: number; top: number; width: number; up: boolean } | null>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const search = items.length > 7;
  const list = useMemo(() => items.filter((x) => matches(x, q)), [items, q]);
  const cur = items.find((x) => x.id === value);

  useLayoutEffect(() => {
    if (!open || !btn.current) return;
    const r = btn.current.getBoundingClientRect();
    const width = Math.max(r.width, 380);
    const up = r.bottom + 340 > innerHeight && r.top > innerHeight - r.bottom;
    setPos({ left: Math.max(8, Math.min(r.left, innerWidth - width - 8)), top: up ? r.top - 4 : r.bottom + 4, width, up });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const out = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node) && !btn.current?.contains(e.target as Node)) setOpen(false);
    };
    // Échap ferme la liste, pas la fenêtre autour.
    const esc = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
        btn.current?.focus();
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
  }, [hover]);

  const show = () => {
    setQ('');
    setHover(Math.max(0, items.findIndex((x) => x.id === value)));
    setOpen(true);
  };
  const choose = (x: PickItem | undefined) => {
    if (!x) return;
    onChange(x.id);
    setOpen(false);
    btn.current?.focus();
  };
  const keys = (e: KeyboardEvent) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const n = list.length;
      if (n) setHover((h) => (h + (e.key === 'ArrowDown' ? 1 : n - 1)) % n);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      choose(list[hover]);
    }
  };

  return (
    <>
      <button
        ref={btn}
        type="button"
        className={`st-dd-btn ${open ? 'open' : ''}`}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={(e) => {
          if (!open && (e.key === 'ArrowDown' || e.key === 'Enter' || e.key === ' ')) {
            e.preventDefault();
            show();
          } else if (open) keys(e);
        }}
      >
        <span className="st-dd-label">
          {cur ? (
            <>
              {cur.name}
              <Meta x={cur} />
            </>
          ) : (
            <span className="nw-muted">{placeholder}</span>
          )}
        </span>
        <ChevronDown size={14} />
      </button>
      {open &&
        pos &&
        createPortal(
          <div
            ref={box}
            className={`st-dd-list nw-pick ${pos.up ? 'up' : ''}`}
            role="listbox"
            style={{ left: pos.left, width: pos.width, maxWidth: pos.width, ...(pos.up ? { bottom: innerHeight - pos.top } : { top: pos.top }) }}
          >
            {search && (
              <input
                className="nw-pick-q"
                autoFocus
                value={q}
                placeholder={t('Search')}
                onChange={(e) => {
                  setQ(e.target.value);
                  setHover(0);
                }}
                onKeyDown={keys}
              />
            )}
            {list.map((x, i) => (
              <div
                key={x.id}
                data-i={i}
                role="option"
                aria-selected={x.id === value}
                className={`st-dd-opt ${x.id === value ? 'on' : ''} ${i === hover ? 'hover' : ''}`}
                onPointerEnter={() => setHover(i)}
                onClick={() => choose(x)}
              >
                <span className="st-dd-check">{x.id === value && <Check size={13} />}</span>
                <span className="st-dd-text">{x.name}</span>
                <Meta x={x} />
              </div>
            ))}
            {!list.length && <div className="st-dd-empty">—</div>}
          </div>,
          document.body,
        )}
    </>
  );
}
