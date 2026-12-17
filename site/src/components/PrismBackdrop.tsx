import { useEffect, useRef } from 'react';
import type { PresetSkin } from '../i18n';

const BAYER4 = [
  [0 / 16, 8 / 16, 2 / 16, 10 / 16],
  [12 / 16, 4 / 16, 14 / 16, 6 / 16],
  [3 / 16, 11 / 16, 1 / 16, 9 / 16],
  [15 / 16, 7 / 16, 13 / 16, 5 / 16],
];

const W = 240;
const H = 136;

function lerp3(a: [number, number, number], b: [number, number, number], t: number): [number, number, number] {
  return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
}

/**
 * Exact web twin of Ableton Skin Lab's Rust Prism Void Bayer 4×4 pixel-dithered liquid-light wave.
 * Smoothly cross-fades its 4-stop palette whenever the user switches presets.
 */
export function PrismBackdrop({ preset }: { preset: PresetSkin }) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const targetRef = useRef(preset.stops);
  targetRef.current = preset.stops;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    canvas.width = W;
    canvas.height = H;
    const imgData = ctx.createImageData(W, H);
    const data = imgData.data;

    const current: [number, number, number][] = targetRef.current.map((s) => [...s] as [number, number, number]);
    const voidCol: [number, number, number] = [8, 8, 12];
    let phase = 0;
    let lastTs = performance.now();
    let raf = 0;
    let acc = 0;

    const render = (now: number) => {
      raf = requestAnimationFrame(render);
      const dt = Math.min((now - lastTs) / 1000, 0.08);
      lastTs = now;
      acc += dt;
      if (acc < 1 / 24) return;
      const step = acc;
      acc = 0;
      phase = (phase + step * 0.68) % (Math.PI * 120);

      // Smooth exponential colour interpolation between presets
      const k = 1 - Math.exp(-step / 0.28);
      const target = targetRef.current;
      for (let i = 0; i < 4; i++) {
        for (let c = 0; c < 3; c++) {
          current[i][c] += (target[i][c] - current[i][c]) * k;
        }
      }

      const [deep, primary, ice, secondary] = current;
      const hot: [number, number, number] = [
        Math.min(255, secondary[0] * 0.68 + 82),
        Math.min(255, secondary[1] * 0.68 + 79),
        Math.min(255, secondary[2] * 0.68 + 77),
      ];

      const t = phase;
      const driftX = 0.032 * Math.sin(t * 0.55);
      const driftY2 = 0.075 * Math.sin(t * 0.62 + 0.9);
      const cx2 = 0.68 + 0.04 * Math.cos(t * 0.48);
      const cx3 = 0.16 + 0.05 * Math.sin(t * 0.44 + 1.4);
      const cy3 = 0.44 + 0.1 * Math.cos(t * 0.52);

      let ptr = 0;
      for (let py = 0; py < H; py++) {
        const y = (py + 0.5) / H;
        const yWarpX = 0.045 * Math.sin(y * 4.8 - t * 0.95) + 0.02 * Math.cos(y * 8.0 + t * 0.65);
        const curve1 = 0.44 + driftX + 0.24 * y + 0.06 * Math.sin(y * 3.5 - t * 0.82);
        const core1Y = Math.max(0, Math.min(1, 1 - Math.abs(y - (0.38 + 0.1 * Math.sin(t * 0.5))) * 1.12));
        const yEnv3 = Math.exp(-Math.pow((y - cy3) / 0.34, 2));
        const bRow = BAYER4[py & 3];

        for (let px = 0; px < W; px++) {
          const x = (px + 0.5) / W;
          const xWarpY = 0.032 * Math.cos(x * 4.6 - t * 0.85) + 0.015 * Math.sin(x * 7.8 + t * 0.52);
          const wx = x + yWarpX;
          const wy = y + xWarpY;

          const d1 = Math.abs(wx - curve1);
          const e1 = Math.exp(-Math.pow(d1 / 0.16, 2));
          const core1 = Math.exp(-Math.pow(d1 / 0.065, 2)) * core1Y;

          const xEnv2 = Math.exp(-Math.pow((x - cx2) / 0.23, 2));
          const xCore2 = Math.exp(-Math.pow((x - (cx2 + 0.02)) / 0.12, 2));
          const xCurve2 = 0.58 + driftY2 - 0.15 * (x - cx2) + 0.048 * Math.sin(x * 5.1 + t * 0.92);
          const d2 = Math.abs(wy - xCurve2);
          const e2 = Math.exp(-Math.pow(d2 / 0.16, 2)) * xEnv2;
          const core2 = Math.exp(-Math.pow(d2 / 0.068, 2)) * xCore2;

          const e3 = Math.exp(-Math.pow((x - cx3) / 0.22, 2)) * yEnv3 * 0.54;

          const w1 = Math.min(1, e1 * 0.82 + e3 * 0.6);
          const w2 = Math.min(1, e2 * 0.96 + e3 * 0.34);
          const total = Math.min(1, w1 + w2);

          const c1 = core1 > 0.01 ? lerp3(primary, ice, Math.min(1, core1 * 0.72)) : lerp3(deep, primary, Math.min(1, w1 * 1.3));
          const c2 = lerp3(secondary, hot, Math.min(1, core2 * 0.45));
          const mix2 = Math.pow(w2 / (w1 + w2 + 1e-4), 0.8);
          const wave = lerp3(c1, c2, mix2);

          const bayer = bRow[px & 3];
          const ditherAmt = Math.pow(total, 0.9);
          const levels = 7;
          const qAlpha = Math.max(0, Math.min(1, Math.floor(ditherAmt * levels + (bayer - 0.5) * 0.96) / levels));
          const col = lerp3(voidCol, wave, qAlpha * 0.78);

          data[ptr++] = Math.round(col[0]);
          data[ptr++] = Math.round(col[1]);
          data[ptr++] = Math.round(col[2]);
          data[ptr++] = 255;
        }
      }
      ctx.putImageData(imgData, 0, 0);
    };

    raf = requestAnimationFrame(render);
    return () => cancelAnimationFrame(raf);
  }, []);

  return (
    <canvas
      ref={canvasRef}
      aria-hidden="true"
      style={{
        position: 'fixed',
        inset: 0,
        width: '100vw',
        height: '100vh',
        imageRendering: 'pixelated',
        pointerEvents: 'none',
        zIndex: 0,
        opacity: 0.9,
      }}
    />
  );
}
