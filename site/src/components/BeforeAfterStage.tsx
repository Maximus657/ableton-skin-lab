import { useCallback, useEffect, useRef, useState } from 'react';
import { motion, useMotionValue, useSpring } from 'motion/react';
import { Film, MoveHorizontal, Sparkles } from 'lucide-react';
import { GIFEncoder, quantize, applyPalette } from 'gifenc';
import { COPY, HERO_PRESETS, type Lang, type PresetSkin } from '../i18n';

interface Props {
  lang: Lang;
  preset: PresetSkin;
  onSelectPreset: (p: PresetSkin) => void;
}

export function BeforeAfterStage({ lang, preset, onSelectPreset }: Props) {
  const t = COPY[lang];
  const stageRef = useRef<HTMLDivElement | null>(null);
  const [dragging, setDragging] = useState(false);
  const [splitPct, setSplitPct] = useState(56);
  const [encodingGif, setEncodingGif] = useState(false);

  // Subtle 3D perspective tilt driven by motion springs (inspired by lume + motion)
  const rotXRaw = useMotionValue(0);
  const rotYRaw = useMotionValue(0);
  const rotX = useSpring(rotXRaw, { stiffness: 180, damping: 24 });
  const rotY = useSpring(rotYRaw, { stiffness: 180, damping: 24 });

  // Gentle initial demo sweep so visitors immediately realize it's draggable
  useEffect(() => {
    let cancelled = false;
    const t1 = window.setTimeout(() => {
      if (!cancelled) setSplitPct(34);
    }, 650);
    const t2 = window.setTimeout(() => {
      if (!cancelled) setSplitPct(62);
    }, 1500);
    return () => {
      cancelled = true;
      window.clearTimeout(t1);
      window.clearTimeout(t2);
    };
  }, [preset.id]);

  const updateFromClientX = useCallback((clientX: number) => {
    const el = stageRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const pct = ((clientX - r.left) / Math.max(1, r.width)) * 100;
    setSplitPct(Math.max(4, Math.min(96, pct)));
  }, []);

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    setDragging(true);
    updateFromClientX(e.clientX);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const el = stageRef.current;
    if (el) {
      const r = el.getBoundingClientRect();
      const nx = (e.clientX - r.left) / Math.max(1, r.width) - 0.5;
      const ny = (e.clientY - r.top) / Math.max(1, r.height) - 0.5;
      rotYRaw.set(nx * 4.5);
      rotXRaw.set(-ny * 3.5);
    }
    if (dragging) {
      updateFromClientX(e.clientX);
    }
  };

  const handlePointerUp = () => {
    setDragging(false);
  };

  const handlePointerLeave = () => {
    setDragging(false);
    rotXRaw.set(0);
    rotYRaw.set(0);
  };

  // Client-side Before/After looping GIF generator powered by mattdesl/gifenc!
  const exportPromoGif = async () => {
    if (encodingGif) return;
    setEncodingGif(true);
    try {
      const loadImg = (src: string) =>
        new Promise<HTMLImageElement>((resolve, reject) => {
          const img = new Image();
          img.crossOrigin = 'anonymous';
          img.onload = () => resolve(img);
          img.onerror = reject;
          img.src = src;
        });
      const [beforeImg, afterImg] = await Promise.all([loadImg('./assets/hero-before.webp'), loadImg(preset.image)]);
      const gw = 720;
      const gh = Math.round((gw * 647) / 1600);
      const canvas = document.createElement('canvas');
      canvas.width = gw;
      canvas.height = gh;
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      if (!ctx) return;

      const gif = GIFEncoder();
      const frames = 20;
      for (let i = 0; i < frames; i++) {
        const u = i / frames;
        // Smooth cosine sweep left -> right -> left
        const frac = 0.14 + 0.72 * (0.5 - 0.5 * Math.cos(u * Math.PI * 2));
        const cutX = Math.round(gw * frac);

        ctx.drawImage(beforeImg, 0, 0, gw, gh);
        ctx.save();
        ctx.beginPath();
        ctx.rect(cutX, 0, gw - cutX, gh);
        ctx.clip();
        ctx.drawImage(afterImg, 0, 0, gw, gh);
        ctx.restore();

        // Crisp glowing split divider line
        ctx.fillStyle = 'rgba(255,255,255,0.9)';
        ctx.fillRect(cutX - 1, 0, 2, gh);

        const rgba = ctx.getImageData(0, 0, gw, gh).data;
        const palette = quantize(rgba, 192);
        const index = applyPalette(rgba, palette);
        gif.writeFrame(index, gw, gh, { palette, delay: 75, repeat: 0 });
      }
      gif.finish();
      const bytes = gif.bytes();
      const copy = new Uint8Array(bytes.byteLength);
      copy.set(bytes);
      const blob = new Blob([copy.buffer], { type: 'image/gif' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `ableton-skin-lab-${preset.id}-before-after.gif`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 5000);
    } finally {
      setEncodingGif(false);
    }
  };

  return (
    <div style={{ perspective: '1400px' }}>
      <motion.div
        ref={stageRef}
        className="stage-shell"
        style={{ rotateX: rotX, rotateY: rotY, transformStyle: 'preserve-3d' }}
        initial={{ opacity: 0, y: 24, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        transition={{ type: 'spring', stiffness: 220, damping: 26 }}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerLeave={handlePointerLeave}
      >
        {/* Stock Ableton Live (Before — Left side) */}
        <img src="./assets/hero-before.webp" alt={t.beforeLabel} className="stage-img" draggable={false} />

        {/* Styled Ableton Skin Lab (After — Right side clipped dynamically) */}
        <img
          src={preset.image}
          alt={`${t.afterLabel} — ${preset.name}`}
          className="stage-img"
          draggable={false}
          style={{
            clipPath: `inset(0 0 0 ${splitPct}%)`,
            transition: dragging ? 'none' : 'clip-path 0.55s cubic-bezier(0.22, 1, 0.36, 1)',
          }}
        />

        {/* Labels */}
        <div className="stage-tag" style={{ left: 14, color: 'rgba(255,255,255,0.78)' }}>
          {t.beforeLabel}
        </div>
        <div
          className="stage-tag"
          style={{
            right: 14,
            color: '#fff',
            borderColor: 'rgba(255,255,255,0.34)',
            background: 'linear-gradient(135deg, rgba(16,16,26,0.74), rgba(16,16,26,0.48))',
          }}
        >
          <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5 }}>
            <Sparkles size={11} /> {preset.name}
          </span>
        </div>

        {/* Liquid Glass Split Divider + Handle */}
        <div
          className="stage-divider"
          style={{
            left: `${splitPct}%`,
            transition: dragging ? 'none' : 'left 0.55s cubic-bezier(0.22, 1, 0.36, 1)',
          }}
        />
        <div
          className="stage-handle"
          style={{
            left: `${splitPct}%`,
            transition: dragging ? 'none' : 'left 0.55s cubic-bezier(0.22, 1, 0.36, 1)',
          }}
        >
          <MoveHorizontal size={18} />
        </div>
      </motion.div>

      {/* Preset Switcher with motion layoutId sliding glass pill + gifenc export */}
      <div
        style={{
          marginTop: 18,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          flexWrap: 'wrap',
          gap: 12,
        }}
      >
        <div className="lg-navbar" role="tablist" aria-label="Hero skin presets">
          {HERO_PRESETS.map((p) => {
            const active = p.id === preset.id;
            return (
              <button
                key={p.id}
                type="button"
                role="tab"
                aria-selected={active}
                data-active={active}
                className="lg-nav-item"
                onClick={() => onSelectPreset(p)}
              >
                {active && (
                  <motion.span
                    layoutId="hero-preset-pill"
                    className="lg-nav-indicator"
                    transition={{ type: 'spring', stiffness: 460, damping: 34 }}
                  />
                )}
                <span
                  style={{
                    width: 8,
                    height: 8,
                    borderRadius: 999,
                    background: p.accent,
                    boxShadow: `0 0 10px ${p.accent}`,
                  }}
                />
                {p.name}
              </button>
            );
          })}
        </div>

        <button
          type="button"
          className="lg-pill"
          style={{ padding: '8px 16px', fontSize: 12.5, fontWeight: 500 }}
          onClick={exportPromoGif}
          disabled={encodingGif}
          title="Generates an animated Before/After GIF directly in your browser using gifenc"
        >
          <Film size={14} />
          {encodingGif ? t.ctaGifBusy : t.ctaGif}
        </button>
      </div>
    </div>
  );
}
