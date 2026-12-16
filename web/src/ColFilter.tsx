// Le filtre d'une colonne : un entonnoir dans son en-tête, qui ouvre un texte à chercher ou des
// valeurs à cocher.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { Filter } from 'lucide-react';
import { t } from '@strata/ui';
import { isSet, type ColFilter } from './devfilter';

export interface Choice {
  value: string;
  label: ReactNode;
  count?: number;
}

export function FilterBtn({ value, onChange, choices }: { value?: ColFilter; onChange: (v: ColFilter) => void; choices?: Choice[] }) {
  const [at, setAt] = useState<DOMRect | null>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!at) return;
    const out = (e: Event) => {
      const n = e.target as Node;
      if (!pop.current?.contains(n) && !btn.current?.contains(n)) setAt(null);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape' || (e.key === 'Enter' && !choices)) {
        e.preventDefault();
        e.stopPropagation();
        setAt(null);
      }
    };
    const gone = () => setAt(null);
    document.addEventListener('mousedown', out, true);
    document.addEventListener('keydown', key, true);
    window.addEventListener('resize', gone);
    return () => {
      document.removeEventListener('mousedown', out, true);
      document.removeEventListener('keydown', key, true);
      window.removeEventListener('resize', gone);
    };
  }, [at]);
  const picked = Array.isArray(value) ? value : [];
  const text = typeof value === 'string' ? value : '';
  return (
    <>
      <button
        ref={btn}
        type="button"
        className={`nw-fbtn ${isSet(value) ? 'on' : ''}`}
        aria-label={t('Filter')}
        title={t('Filter')}
        draggable={false}
        onDragStart={(e) => {
          e.preventDefault();
          e.stopPropagation();
        }}
        onClick={(e) => {
          e.stopPropagation();
          setAt(at ? null : e.currentTarget.getBoundingClientRect());
        }}
      >
        <Filter size={11} />
      </button>
      {at &&
        createPortal(
          // Un portail : ses clics remonteraient jusqu'à l'en-tête (le tri) ; arrêtés ici.
          <div
            ref={pop}
            className="nw-fpop"
            style={{ top: at.bottom + 4, left: Math.max(8, Math.min(at.left - 8, window.innerWidth - 248)) }}
            onClick={(e) => e.stopPropagation()}
            onMouseDown={(e) => e.stopPropagation()}
            onDragStart={(e) => e.stopPropagation()}
          >
            {choices ? (
              <>
                {choices.map((c) => (
                  <label key={c.value} className="nw-fopt">
                    <input
                      type="checkbox"
                      className="nw-tick"
                      checked={picked.includes(c.value)}
                      onChange={(e) => onChange(e.target.checked ? [...picked, c.value] : picked.filter((v) => v !== c.value))}
                    />
                    <span className="nw-st">{c.label}</span>
                    {c.count !== undefined && <small className="nw-mono nw-muted">{c.count}</small>}
                  </label>
                ))}
                {picked.length > 0 && (
                  <button type="button" className="st-btn small nw-fclear" onClick={() => onChange([])}>
                    {t('All')}
                  </button>
                )}
              </>
            ) : (
              <input className="nw-fin" value={text} autoFocus placeholder="—" onChange={(e) => onChange(e.target.value)} />
            )}
          </div>,
          document.body,
        )}
    </>
  );
}
