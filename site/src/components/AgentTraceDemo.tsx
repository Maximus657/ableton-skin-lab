import { useEffect, useState } from 'react';
import { motion } from 'motion/react';
import { Bot, Check, Copy, Play, ShieldCheck, Terminal } from 'lucide-react';
import { COPY, type Lang } from '../i18n';

interface TraceStep {
  method: string;
  endpoint: string;
  detail: string;
  ms: string;
  preview: string;
}

const STEPS: TraceStep[] = [
  {
    method: 'GET',
    endpoint: '/v1/info',
    detail: 'Read Live 12 snapshot geometry (2560×1080 · 6 panels)',
    ms: '12ms',
    preview: './assets/hero-before.webp',
  },
  {
    method: 'POST',
    endpoint: '/v1/skins',
    detail: 'Create skin "Scarlet Rain Bokeh" & switch active',
    ms: '8ms',
    preview: './assets/hero-before.webp',
  },
  {
    method: 'POST',
    endpoint: '/v1/skin/layers',
    detail: 'Mount artwork in window · blur: 0.72 · brightness: 0.42',
    ms: '41ms',
    preview: './assets/after-ultraviolet.webp',
  },
  {
    method: 'PUT',
    endpoint: '/v1/skin/colors',
    detail: 'Calibrate OKLCH palette (hue 24°, depth 0.92, accent #ff4d63)',
    ms: '19ms',
    preview: './assets/after-scarlet.webp',
  },
  {
    method: 'GET',
    endpoint: '/v1/preview.png',
    detail: 'Visual self-check passed · contrast ratio ≥ 7.4:1 ✓',
    ms: '64ms',
    preview: './assets/after-scarlet.webp',
  },
];

const MCP_SNIPPET = `{
  "mcpServers": {
    "ableton-skin-lab": {
      "url": "http://127.0.0.1:47831/mcp",
      "headers": {
        "Authorization": "Bearer asl_your_local_key"
      }
    }
  }
}`;

/**
 * Interactive AI / MCP Execution Trace inspired by flohoeller/affectui:
 * visualizes tool calls, run loop timing, live visual output, and human-in-the-loop approval.
 */
export function AgentTraceDemo({ lang }: { lang: Lang }) {
  const t = COPY[lang];
  const [stepIdx, setStepIdx] = useState(STEPS.length - 1);
  const [running, setRunning] = useState(false);
  const [copied, setCopied] = useState(false);

  const replay = () => {
    setStepIdx(0);
    setRunning(true);
  };

  useEffect(() => {
    if (!running) return;
    if (stepIdx >= STEPS.length - 1) {
      setRunning(false);
      return;
    }
    const timer = window.setTimeout(() => setStepIdx((s) => s + 1), 820);
    return () => window.clearTimeout(timer);
  }, [running, stepIdx]);

  const copyMcp = async () => {
    try {
      await navigator.clipboard.writeText(MCP_SNIPPET);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      // ignore
    }
  };

  const currentPreview = STEPS[Math.min(stepIdx, STEPS.length - 1)].preview;

  return (
    <section id="ai" className="section">
      <div className="section-kicker">{t.aiKicker}</div>
      <h2 className="section-title">{t.aiTitle}</h2>
      <p className="section-sub">{t.aiSub}</p>

      <div className="trace-grid">
        {/* Left: affectui-style Agent Run Loop & Tool Calls */}
        <div className="lg-panel" style={{ borderRadius: 20, padding: 20, display: 'flex', flexDirection: 'column', gap: 12 }}>
          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
            <div style={{ display: 'inline-flex', alignItems: 'center', gap: 9 }}>
              <span className="pulse-dot" />
              <Bot size={16} color="var(--accent)" />
              <span className="font-mono" style={{ fontSize: 12, fontWeight: 600 }}>
                MCP AGENT TRACE · 127.0.0.1:47831
              </span>
            </div>
            <button
              type="button"
              className="lg-pill"
              style={{ padding: '6px 12px', fontSize: 12, fontWeight: 500 }}
              onClick={replay}
            >
              <Play size={12} /> {t.aiReplay}
            </button>
          </div>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            {STEPS.map((st, idx) => {
              const state = idx < stepIdx ? 'done' : idx === stepIdx ? (running ? 'active' : 'done') : 'pending';
              const verbColor =
                st.method === 'POST' ? '#b47cff' : st.method === 'PUT' ? '#ff9642' : '#4ee082';
              return (
                <motion.div
                  key={st.endpoint + idx}
                  className="trace-step"
                  data-state={state}
                  initial={false}
                  animate={{ opacity: state === 'pending' ? 0.36 : 1 }}
                  transition={{ duration: 0.25 }}
                >
                  <span
                    className="font-mono"
                    style={{
                      fontSize: 10.5,
                      fontWeight: 700,
                      color: verbColor,
                      background: 'rgba(255,255,255,0.06)',
                      padding: '3px 7px',
                      borderRadius: 6,
                      minWidth: 46,
                      textAlign: 'center',
                    }}
                  >
                    {st.method}
                  </span>
                  <div style={{ minWidth: 0, flex: 1 }}>
                    <div className="font-mono" style={{ fontSize: 12, color: '#fff', fontWeight: 600 }}>
                      {st.endpoint}
                    </div>
                    <div style={{ fontSize: 12, color: 'var(--muted)', marginTop: 1 }}>{st.detail}</div>
                  </div>
                  <span className="font-mono" style={{ fontSize: 11, color: 'rgba(255,255,255,0.45)' }}>
                    {state === 'done' ? `✓ ${st.ms}` : state === 'active' ? '…' : ''}
                  </span>
                </motion.div>
              );
            })}
          </div>

          {/* affectui-style Human Approval Gate */}
          <div
            style={{
              marginTop: 'auto',
              padding: '12px 14px',
              borderRadius: 12,
              background: 'rgba(78, 224, 130, 0.08)',
              border: '1px solid rgba(78, 224, 130, 0.26)',
              display: 'flex',
              alignItems: 'center',
              gap: 10,
            }}
          >
            <ShieldCheck size={18} color="#4ee082" style={{ flexShrink: 0 }} />
            <div>
              <div style={{ fontSize: 12.5, fontWeight: 600, color: '#d7ffea' }}>{t.aiApprovalTitle}</div>
              <div style={{ fontSize: 12, color: 'rgba(215,255,234,0.72)' }}>{t.aiApprovalDesc}</div>
            </div>
          </div>
        </div>

        {/* Right: Live Render Preview + Ready-to-Paste MCP Config */}
        <div className="lg-panel" style={{ borderRadius: 20, padding: 20, display: 'flex', flexDirection: 'column', gap: 14 }}>
          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
            <span className="font-mono" style={{ fontSize: 11.5, color: 'var(--muted)' }}>
              LIVE RENDER OUTPUT (/v1/preview.png)
            </span>
            <span className="font-mono" style={{ fontSize: 11, color: '#4ee082' }}>
              STEP {stepIdx + 1}/{STEPS.length}
            </span>
          </div>

          <div
            style={{
              borderRadius: 12,
              overflow: 'hidden',
              border: '1px solid rgba(255,255,255,0.14)',
              aspectRatio: '1600 / 647',
              background: '#09090d',
            }}
          >
            <motion.img
              key={currentPreview}
              src={currentPreview}
              alt="AI agent preview render"
              initial={{ opacity: 0.45, scale: 1.015 }}
              animate={{ opacity: 1, scale: 1 }}
              transition={{ duration: 0.38 }}
              style={{ width: '100%', height: '100%', objectFit: 'cover', display: 'block' }}
            />
          </div>

          <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginTop: 2 }}>
            <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6, fontSize: 12.5, fontWeight: 600 }}>
              <Terminal size={14} color="var(--accent)" /> Claude Code · Cursor · Antigravity
            </span>
            <button
              type="button"
              className="lg-pill"
              style={{ padding: '5px 12px', fontSize: 11.5 }}
              onClick={copyMcp}
            >
              {copied ? <Check size={12} color="#4ee082" /> : <Copy size={12} />}
              {copied ? t.aiCopied : t.aiCopyMcp}
            </button>
          </div>

          <pre
            className="font-mono"
            style={{
              background: 'rgba(6, 6, 10, 0.85)',
              border: '1px solid rgba(255, 255, 255, 0.1)',
              borderRadius: 12,
              padding: 14,
              fontSize: 11.5,
              lineHeight: 1.5,
              color: '#d8d8ec',
              overflowX: 'auto',
            }}
          >
            {MCP_SNIPPET}
          </pre>
        </div>
      </div>
    </section>
  );
}
