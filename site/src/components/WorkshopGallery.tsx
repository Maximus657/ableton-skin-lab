import { useEffect, useMemo, useRef, useState } from 'react';
import { motion, AnimatePresence } from 'motion/react';
import { animate, stagger } from 'animejs';
import { Download, Heart, Search, Sparkles, X } from 'lucide-react';
import { COPY, type Lang } from '../i18n';

const WORKSHOP_API = 'https://ableton-skin-lab-workshop.ableton-skin-lab.workers.dev/api/skins?sort=popular&limit=120';
const DOWNLOAD_URL = 'https://github.com/Maximus657/ableton-skin-lab/releases/latest/download/AbletonSkinLab.exe';

export interface WorkshopItem {
  id: string;
  name: string;
  author: string;
  description: string;
  tags: string;
  colors: [number, number, number][];
  preview_url: string;
  downloads: number;
  likes: number;
  created_at: number;
  size: number;
}

const QUICK_TAGS = ['all', 'anime', 'blur', 'dark', 'lofi', 'cyberpunk', 'minimal', 'ink'];

export function WorkshopGallery({ lang, onCountLoaded }: { lang: Lang; onCountLoaded?: (n: number) => void }) {
  const t = COPY[lang];
  const [items, setItems] = useState<WorkshopItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [query, setQuery] = useState('');
  const [tag, setTag] = useState('all');
  const [sort, setSort] = useState<'popular' | 'new' | 'liked'>('popular');
  const [visibleCount, setVisibleCount] = useState(12);
  const [zoom, setZoom] = useState<WorkshopItem | null>(null);
  const gridRef = useRef<HTMLDivElement | null>(null);
  const counterRef = useRef<HTMLSpanElement | null>(null);

  useEffect(() => {
    let alive = true;
    fetch(WORKSHOP_API)
      .then((r) => r.json())
      .then((data) => {
        if (!alive) return;
        const list: WorkshopItem[] = Array.isArray(data?.skins) ? data.skins : [];
        setItems(list);
        setLoading(false);
        onCountLoaded?.(list.length);
        // Anime.js v4 kinetic counter animation
        if (counterRef.current && list.length > 0) {
          const obj = { val: 0 };
          animate(obj, {
            val: list.length,
            duration: 950,
            ease: 'outExpo',
            onUpdate: () => {
              if (counterRef.current) {
                counterRef.current.textContent = String(Math.round(obj.val));
              }
            },
          });
        }
      })
      .catch(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [onCountLoaded]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = items.filter((s) => {
      if (tag !== 'all') {
        const tl = (s.tags || '').toLowerCase();
        if (!tl.includes(tag)) return false;
      }
      if (!q) return true;
      return (
        s.name.toLowerCase().includes(q) ||
        s.author.toLowerCase().includes(q) ||
        (s.tags || '').toLowerCase().includes(q) ||
        (s.description || '').toLowerCase().includes(q)
      );
    });
    return [...list].sort((a, b) => {
      if (sort === 'new') return (b.created_at || 0) - (a.created_at || 0);
      if (sort === 'liked') return b.likes - a.likes || b.downloads - a.downloads;
      return b.downloads - a.downloads || b.likes - a.likes;
    });
  }, [items, query, tag, sort]);

  const shown = filtered.slice(0, visibleCount);

  // Anime.js v4 staggered grid reveal whenever filter/sort changes
  useEffect(() => {
    const el = gridRef.current;
    if (!el || shown.length === 0) return;
    const cards = el.querySelectorAll('.ws-card');
    if (cards.length === 0) return;
    animate(cards, {
      opacity: [0, 1],
      translateY: [16, 0],
      scale: [0.97, 1],
      duration: 420,
      delay: stagger(32, { start: 0 }),
      ease: 'outCubic',
    });
  }, [tag, sort, loading, visibleCount]);

  return (
    <section id="workshop" className="section">
      <div style={{ display: 'flex', alignItems: 'flex-end', justifyContent: 'space-between', flexWrap: 'wrap', gap: 18 }}>
        <div>
          <div className="section-kicker">{t.wsKicker}</div>
          <h2 className="section-title">
            <span ref={counterRef}>{items.length || 107}</span>+ {lang === 'ru' ? 'скинов в один клик' : 'skins in one click'}
          </h2>
          <p className="section-sub">{t.wsSub}</p>
        </div>

        {/* Search + Motion sliding sort dock */}
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
          <div style={{ position: 'relative' }}>
            <Search
              size={14}
              style={{ position: 'absolute', left: 13, top: '50%', transform: 'translateY(-50%)', color: 'var(--muted)' }}
            />
            <input
              type="text"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setVisibleCount(12);
              }}
              placeholder={t.wsSearch}
              className="search-input"
            />
          </div>

          <div className="lg-navbar" role="tablist">
            {(
              [
                ['popular', t.wsSortPop],
                ['new', t.wsSortNew],
                ['liked', t.wsSortTop],
              ] as const
            ).map(([k, lbl]) => {
              const active = sort === k;
              return (
                <button
                  key={k}
                  type="button"
                  data-active={active}
                  className="lg-nav-item"
                  onClick={() => setSort(k)}
                >
                  {active && (
                    <motion.span
                      layoutId="ws-sort-pill"
                      className="lg-nav-indicator"
                      transition={{ type: 'spring', stiffness: 460, damping: 34 }}
                    />
                  )}
                  {lbl}
                </button>
              );
            })}
          </div>
        </div>
      </div>

      {/* Quick tag pills */}
      <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginTop: 18 }}>
        {QUICK_TAGS.map((tg) => (
          <button
            key={tg}
            type="button"
            className="tag-chip"
            data-active={tag === tg}
            onClick={() => {
              setTag(tg);
              setVisibleCount(12);
            }}
          >
            {tg === 'all' ? (lang === 'ru' ? 'Все стили' : 'All styles') : `#${tg}`}
          </button>
        ))}
      </div>

      {loading ? (
        <div className="lg-panel" style={{ marginTop: 22, borderRadius: 18, padding: 48, textAlign: 'center', color: 'var(--muted)' }}>
          <Sparkles size={20} style={{ marginBottom: 8, opacity: 0.7 }} />
          <div>{t.wsLoading}</div>
        </div>
      ) : shown.length === 0 ? (
        <div className="lg-panel" style={{ marginTop: 22, borderRadius: 18, padding: 44, textAlign: 'center', color: 'var(--muted)' }}>
          {t.wsEmpty}
        </div>
      ) : (
        <>
          <div ref={gridRef} className="ws-grid">
            {shown.map((item) => (
              <div key={item.id} className="ws-card" onClick={() => setZoom(item)}>
                <img src={item.preview_url} alt={item.name} loading="lazy" />
                <div className="ws-card-scrim" />
                <div
                  style={{
                    position: 'absolute',
                    left: 12,
                    right: 12,
                    bottom: 10,
                    display: 'flex',
                    alignItems: 'flex-end',
                    justifyContent: 'space-between',
                    gap: 8,
                  }}
                >
                  <div style={{ minWidth: 0 }}>
                    <div
                      style={{
                        fontSize: 13.5,
                        fontWeight: 700,
                        color: '#fff',
                        whiteSpace: 'nowrap',
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                      }}
                    >
                      {item.name}
                    </div>
                    <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginTop: 2 }}>
                      <span className="font-serif-italic" style={{ fontSize: 12.5, color: 'rgba(255,255,255,0.72)' }}>
                        by {item.author}
                      </span>
                      {item.colors?.length > 0 && (
                        <span style={{ display: 'inline-flex', height: 5, width: 32, borderRadius: 99, overflow: 'hidden' }}>
                          {item.colors.slice(0, 4).map((rgb, i) => (
                            <span key={i} style={{ flex: 1, background: `rgb(${rgb[0]},${rgb[1]},${rgb[2]})` }} />
                          ))}
                        </span>
                      )}
                    </div>
                  </div>

                  <div style={{ display: 'inline-flex', gap: 6, flexShrink: 0 }}>
                    <span
                      className="font-mono"
                      style={{
                        fontSize: 11,
                        padding: '3px 8px',
                        borderRadius: 999,
                        background: 'rgba(10,10,16,0.72)',
                        border: '1px solid rgba(255,255,255,0.16)',
                        display: 'inline-flex',
                        alignItems: 'center',
                        gap: 4,
                      }}
                    >
                      <Heart size={10} color="#ff5e8a" /> {item.likes}
                    </span>
                    <span
                      className="font-mono"
                      style={{
                        fontSize: 11,
                        padding: '3px 8px',
                        borderRadius: 999,
                        background: 'rgba(10,10,16,0.72)',
                        border: '1px solid rgba(255,255,255,0.16)',
                        display: 'inline-flex',
                        alignItems: 'center',
                        gap: 4,
                      }}
                    >
                      <Download size={10} /> {item.downloads}
                    </span>
                  </div>
                </div>
              </div>
            ))}
          </div>

          {filtered.length > visibleCount && (
            <div style={{ textAlign: 'center', marginTop: 26 }}>
              <button
                type="button"
                className="lg-pill"
                style={{ padding: '11px 24px', fontSize: 13.5, fontWeight: 600 }}
                onClick={() => setVisibleCount((c) => c + 15)}
              >
                {t.wsShowMore} ({filtered.length - visibleCount})
              </button>
            </div>
          )}
        </>
      )}

      {/* Motion Animated Preview Lightbox */}
      <AnimatePresence>
        {zoom && (
          <motion.div
            className="modal-backdrop"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={() => setZoom(null)}
          >
            <motion.div
              className="lg-panel"
              style={{ maxWidth: 980, width: '100%', borderRadius: 22, padding: 22 }}
              initial={{ opacity: 0, scale: 0.94, y: 16 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95, y: 12 }}
              transition={{ type: 'spring', stiffness: 360, damping: 30 }}
              onClick={(e) => e.stopPropagation()}
            >
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 14 }}>
                <div>
                  <div style={{ fontSize: 20, fontWeight: 700 }}>{zoom.name}</div>
                  <div className="font-serif-italic" style={{ fontSize: 14, color: 'var(--muted)' }}>
                    by {zoom.author} {zoom.tags ? `· ${zoom.tags}` : ''}
                  </div>
                </div>
                <button
                  type="button"
                  className="lg-pill"
                  style={{ width: 34, height: 34, padding: 0 }}
                  onClick={() => setZoom(null)}
                  aria-label={t.close}
                >
                  <X size={16} />
                </button>
              </div>
              <img
                src={zoom.preview_url}
                alt={zoom.name}
                style={{ width: '100%', borderRadius: 14, border: '1px solid rgba(255,255,255,0.14)', display: 'block' }}
              />
              {zoom.description && (
                <p style={{ marginTop: 12, fontSize: 14, color: 'rgba(232,232,245,0.82)', lineHeight: 1.5 }}>{zoom.description}</p>
              )}
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginTop: 18, flexWrap: 'wrap', gap: 10 }}>
                <div style={{ display: 'flex', gap: 12, color: 'var(--muted)', fontSize: 13 }}>
                  <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5 }}>
                    <Heart size={14} color="#ff5e8a" /> {zoom.likes}
                  </span>
                  <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5 }}>
                    <Download size={14} /> {zoom.downloads}
                  </span>
                </div>
                <a href={DOWNLOAD_URL} className="lg-pill lg-cta" style={{ padding: '10px 22px', fontSize: 13.5, fontWeight: 600 }}>
                  <Download size={15} /> {t.wsInstallCta}
                </a>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </section>
  );
}
