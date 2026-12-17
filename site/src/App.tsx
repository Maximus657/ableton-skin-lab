import { useEffect, useState } from 'react';
import { motion, AnimatePresence } from 'motion/react';
import { Cpu, Download, Github, Layers, ShieldCheck, Sparkles, X } from 'lucide-react';
import { COPY, HERO_PRESETS, type Lang, type PresetSkin } from './i18n';
import { PrismBackdrop } from './components/PrismBackdrop';
import { BeforeAfterStage } from './components/BeforeAfterStage';
import { WorkshopGallery } from './components/WorkshopGallery';
import { AgentTraceDemo } from './components/AgentTraceDemo';

const DOWNLOAD_URL = 'https://github.com/Maximus657/ableton-skin-lab/releases/latest/download/AbletonSkinLab.exe';
const GITHUB_URL = 'https://github.com/Maximus657/ableton-skin-lab';

export function App() {
  const [lang, setLang] = useState<Lang>(() =>
    typeof navigator !== 'undefined' && navigator.language.toLowerCase().startsWith('ru') ? 'ru' : 'en'
  );
  const [preset, setPreset] = useState<PresetSkin>(HERO_PRESETS[0]);
  const [wsCount, setWsCount] = useState<number>(107);
  const [showSmart, setShowSmart] = useState(false);

  const t = COPY[lang];

  useEffect(() => {
    document.documentElement.style.setProperty('--accent', preset.accent);
    document.documentElement.style.setProperty('--accent2', preset.accent2);
  }, [preset]);

  const featIcons = [Layers, Sparkles, Cpu];

  return (
    <>
      <PrismBackdrop preset={preset} />

      {/* Floating Liquid Glass Topbar */}
      <div className="container" style={{ paddingTop: 6 }}>
        <header className="topbar lg-panel">
          <a
            href="#"
            style={{ display: 'inline-flex', alignItems: 'center', gap: 10, textDecoration: 'none', color: '#fff', fontWeight: 700, fontSize: 15 }}
          >
            <img src="./assets/icon.png" alt="Ableton Skin Lab" width={30} height={30} style={{ borderRadius: 8 }} />
            <span>Ableton Skin Lab</span>
          </a>

          <nav className="topbar-links" style={{ display: 'inline-flex', alignItems: 'center', gap: 22, fontSize: 13.5 }}>
            <a href="#features" style={{ color: 'rgba(255,255,255,0.76)', textDecoration: 'none' }}>
              {t.navFeatures}
            </a>
            <a href="#workshop" style={{ color: 'rgba(255,255,255,0.76)', textDecoration: 'none' }}>
              {t.navWorkshop} · {wsCount}
            </a>
            <a href="#ai" style={{ color: 'rgba(255,255,255,0.76)', textDecoration: 'none' }}>
              {t.navAi}
            </a>
          </nav>

          <div style={{ display: 'inline-flex', alignItems: 'center', gap: 10 }}>
            <div className="lg-navbar" style={{ padding: 3 }}>
              {(['en', 'ru'] as const).map((code) => (
                <button
                  key={code}
                  type="button"
                  data-active={lang === code}
                  className="lg-nav-item"
                  style={{ padding: '5px 10px', fontSize: 11.5 }}
                  onClick={() => setLang(code)}
                >
                  {lang === code && (
                    <motion.span
                      layoutId="lang-pill"
                      className="lg-nav-indicator"
                      transition={{ type: 'spring', stiffness: 480, damping: 34 }}
                    />
                  )}
                  {code.toUpperCase()}
                </button>
              ))}
            </div>

            <a href={DOWNLOAD_URL} className="lg-pill lg-cta" style={{ padding: '8px 16px', fontSize: 13, fontWeight: 600 }}>
              <Download size={14} /> {t.navDownload}
            </a>
          </div>
        </header>
      </div>

      <main className="container">
        {/* HERO */}
        <section className="hero-section">
          <motion.div
            initial={{ opacity: 0, y: 14 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.45 }}
            className="hero-badge lg-panel"
          >
            <span className="pulse-dot" />
            <span>{t.badge}</span>
          </motion.div>

          <motion.h1
            className="hero-title"
            initial={{ opacity: 0, y: 18 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.55, delay: 0.05 }}
          >
            {t.heroLine1}
            <br />
            <span className="font-serif-italic" style={{ fontWeight: 400, letterSpacing: '-0.01em' }}>
              {t.heroLine2}
            </span>
          </motion.h1>

          <motion.p
            className="hero-subtitle"
            initial={{ opacity: 0, y: 16 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.55, delay: 0.1 }}
          >
            {t.heroSub}
          </motion.p>

          <motion.div
            className="hero-actions"
            initial={{ opacity: 0, y: 16 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.55, delay: 0.15 }}
          >
            <a href={DOWNLOAD_URL} className="lg-pill lg-cta" style={{ padding: '14px 28px', fontSize: 15, fontWeight: 700 }}>
              <Download size={17} /> {t.ctaDownload}
            </a>
            <a
              href={GITHUB_URL}
              target="_blank"
              rel="noreferrer"
              className="lg-pill"
              style={{ padding: '14px 22px', fontSize: 14.5, fontWeight: 600 }}
            >
              <Github size={16} /> {t.ctaGithub}
            </a>
          </motion.div>

          <div className="trust-row">
            <span className="trust-item">
              <ShieldCheck size={14} color="#4ee082" /> {t.trust1}
            </span>
            <span className="trust-item">· {t.trust2}</span>
            <span className="trust-item">· {t.trust3}</span>
            <span className="trust-item">· {t.trust4}</span>
            <button
              type="button"
              onClick={() => setShowSmart(true)}
              style={{
                background: 'none',
                border: 'none',
                color: 'var(--accent)',
                cursor: 'pointer',
                fontSize: 12.5,
                textDecoration: 'underline',
              }}
            >
              {t.smartscreenLink}
            </button>
          </div>

          <BeforeAfterStage lang={lang} preset={preset} onSelectPreset={setPreset} />
        </section>

        {/* FEATURES */}
        <section id="features" className="section">
          <div className="section-kicker">{t.featKicker}</div>
          <h2 className="section-title">{t.featTitle}</h2>
          <p className="section-sub">{t.featSub}</p>

          <div className="bento-grid">
            {t.feats.map((f, i) => {
              const IconComp = featIcons[i];
              return (
                <motion.div
                  key={f.title}
                  className="bento-card lg-panel"
                  initial={{ opacity: 0, y: 20 }}
                  whileInView={{ opacity: 1, y: 0 }}
                  viewport={{ once: true, amount: 0.25 }}
                  transition={{ duration: 0.42, delay: i * 0.08 }}
                >
                  <div className="bento-icon">
                    <IconComp size={20} />
                  </div>
                  <h3 style={{ fontSize: 18, fontWeight: 700 }}>{f.title}</h3>
                  <p style={{ fontSize: 14, color: 'rgba(218,218,236,0.74)', lineHeight: 1.58 }}>{f.desc}</p>
                </motion.div>
              );
            })}
          </div>
        </section>

        {/* LIVE WORKSHOP */}
        <WorkshopGallery lang={lang} onCountLoaded={setWsCount} />

        {/* AFFECTUI-INSPIRED AI / MCP TRACE */}
        <AgentTraceDemo lang={lang} />

        {/* FOOTER */}
        <footer
          style={{
            marginTop: 72,
            padding: '28px 0 54px',
            borderTop: '1px solid rgba(255,255,255,0.1)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            flexWrap: 'wrap',
            gap: 14,
            fontSize: 13,
            color: 'var(--muted)',
          }}
        >
          <div style={{ display: 'inline-flex', alignItems: 'center', gap: 10 }}>
            <img src="./assets/icon.png" alt="" width={22} height={22} style={{ borderRadius: 6 }} />
            <span>
              Ableton Skin Lab · {t.footerMade}{' '}
              <a
                href="https://www.youtube.com/@blueberry.4677"
                target="_blank"
                rel="noreferrer"
                style={{ color: '#fff', textDecoration: 'none' }}
              >
                blueberry
              </a>
            </span>
          </div>
          <div style={{ display: 'inline-flex', alignItems: 'center', gap: 16 }}>
            <span>{t.footerOpen}</span>
            <a href={GITHUB_URL} target="_blank" rel="noreferrer" style={{ color: 'var(--accent)', textDecoration: 'none' }}>
              GitHub →
            </a>
          </div>
        </footer>
      </main>

      {/* SmartScreen Info Modal */}
      <AnimatePresence>
        {showSmart && (
          <motion.div
            className="modal-backdrop"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={() => setShowSmart(false)}
          >
            <motion.div
              className="lg-panel"
              style={{ maxWidth: 500, width: '100%', borderRadius: 20, padding: 24 }}
              initial={{ opacity: 0, scale: 0.94, y: 12 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95 }}
              onClick={(e) => e.stopPropagation()}
            >
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 12 }}>
                <div style={{ display: 'inline-flex', alignItems: 'center', gap: 8, fontWeight: 700, fontSize: 17 }}>
                  <ShieldCheck size={18} color="#4ee082" /> {t.smartTitle}
                </div>
                <button
                  type="button"
                  className="lg-pill"
                  style={{ width: 30, height: 30, padding: 0 }}
                  onClick={() => setShowSmart(false)}
                >
                  <X size={14} />
                </button>
              </div>
              <p style={{ fontSize: 14, lineHeight: 1.6, color: 'rgba(230,230,245,0.82)' }}>{t.smartBody}</p>
              <div style={{ marginTop: 18, display: 'flex', justifyContent: 'flex-end', gap: 10 }}>
                <a
                  href={GITHUB_URL}
                  target="_blank"
                  rel="noreferrer"
                  className="lg-pill"
                  style={{ padding: '8px 16px', fontSize: 13 }}
                >
                  <Github size={14} /> GitHub
                </a>
                <button
                  type="button"
                  className="lg-pill lg-cta"
                  style={{ padding: '8px 18px', fontSize: 13, fontWeight: 600 }}
                  onClick={() => setShowSmart(false)}
                >
                  {t.close}
                </button>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}
