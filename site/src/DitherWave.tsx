import { useEffect, useRef } from 'react';

// Same look as the app's background: flowing light ribbons, Bayer 4x4 ordered dithering on a
// coarse pixel grid. Its two colours are the skin's, and glide over when the skin changes.
const FRAG = `
precision mediump float;
uniform vec2 uRes;
uniform float uTime;
uniform float uFlip;
uniform vec3 uA;
uniform vec3 uB;

const vec3 VOID = vec3(0.027, 0.027, 0.047);

float bayer2(vec2 a) { a = floor(a); return fract(a.x / 2.0 + a.y * a.y * 0.75); }
float bayer4(vec2 a) { return bayer2(0.5 * a) * 0.25 + bayer2(a); }

void main() {
  vec2 p = gl_FragCoord.xy;
  vec2 uv = p / uRes;
  float x = mix(uv.x, 1.0 - uv.x, uFlip);
  float y = 1.0 - uv.y;
  float t = uTime;

  float wx = x + 0.046 * sin(y * 4.8 - t * 0.95) + 0.022 * cos(y * 8.2 + t * 0.65);
  float wy = y + 0.034 * cos(x * 4.6 - t * 0.85) + 0.016 * sin(x * 7.8 + t * 0.52);

  // first ribbon sweeping top to bottom
  float c1 = 0.56 + 0.035 * sin(t * 0.55) + 0.20 * y + 0.06 * sin(y * 3.5 - t * 0.82);
  float d1 = abs(wx - c1);
  float e1 = exp(-pow(d1 / 0.15, 2.0));
  float core1 = exp(-pow(d1 / 0.055, 2.0));

  // second ribbon crossing it
  float cx2 = 0.76 + 0.04 * cos(t * 0.48);
  float curve2 = 0.62 + 0.07 * sin(t * 0.62 + 0.9) - 0.18 * (x - cx2) + 0.05 * sin(x * 5.1 + t * 0.92);
  float d2 = abs(wy - curve2);
  float env2 = exp(-pow((x - cx2) / 0.22, 2.0));
  float e2 = exp(-pow(d2 / 0.12, 2.0)) * env2;
  float core2 = exp(-pow(d2 / 0.045, 2.0)) * env2;

  // keep the text side and the nav calm
  float mask = smoothstep(0.40, 0.70, x) * smoothstep(0.04, 0.24, y);
  float w1 = e1 * mask;
  float w2 = e2 * mask * 0.85;
  float total = clamp(w1 + w2, 0.0, 1.0);

  vec3 ice = mix(uA, vec3(1.0), 0.82);
  vec3 body = mix(uA * 0.24, uA, clamp(w1 * 1.5, 0.0, 1.0));
  body = mix(body, ice, clamp(core1 * mask * 0.7, 0.0, 1.0));
  vec3 second = mix(uB, ice, core2 * 0.4);
  vec3 wave = mix(body, second, pow(w2 / (w1 + w2 + 1e-4), 0.85));

  float levels = 6.0;
  float q = clamp(floor(pow(total, 0.9) * levels + (bayer4(p) - 0.5) * 0.96) / levels, 0.0, 1.0);
  gl_FragColor = vec4(mix(VOID, wave, q), 1.0);
}`;

const VERT = `
attribute vec2 a;
void main() { gl_Position = vec4(a, 0.0, 1.0); }`;

const PIXEL = 4; // CSS px per dither cell

const rgb = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);

export function DitherWave({ a, b, flip = false }: { a: string; b: string; flip?: boolean }) {
  const ref = useRef<HTMLCanvasElement | null>(null);
  const goal = useRef<number[]>([]);
  const kick = useRef(() => {});

  useEffect(() => {
    goal.current = [...rgb(a), ...rgb(b)];
    kick.current();
  }, [a, b]);

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const gl = canvas.getContext('webgl', { antialias: false, alpha: false, preserveDrawingBuffer: false });
    if (!gl) return;

    const compile = (type: number, src: string) => {
      const s = gl.createShader(type)!;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      return s;
    };
    const prog = gl.createProgram()!;
    gl.attachShader(prog, compile(gl.VERTEX_SHADER, VERT));
    gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, FRAG));
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return;
    gl.useProgram(prog);

    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, 'a');
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);

    const uRes = gl.getUniformLocation(prog, 'uRes');
    const uTime = gl.getUniformLocation(prog, 'uTime');
    const uA = gl.getUniformLocation(prog, 'uA');
    const uB = gl.getUniformLocation(prog, 'uB');
    let shown = [...goal.current];
    gl.uniform1f(gl.getUniformLocation(prog, 'uFlip'), flip ? 1 : 0);

    const resize = () => {
      const w = Math.max(1, Math.ceil(canvas.clientWidth / PIXEL));
      const h = Math.max(1, Math.ceil(canvas.clientHeight / PIXEL));
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
        gl.viewport(0, 0, w, h);
      }
      gl.uniform2f(uRes, w, h);
    };

    const still = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    let visible = true;
    let raf = 0;
    const start = performance.now() - 8000;

    const draw = (now: number) => {
      resize();
      shown = still ? goal.current : shown.map((v, i) => v + (goal.current[i] - v) * 0.06);
      gl.uniform3f(uA, shown[0], shown[1], shown[2]);
      gl.uniform3f(uB, shown[3], shown[4], shown[5]);
      gl.uniform1f(uTime, still ? 5.6 : ((now - start) / 1000) * 0.7);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      if (!still && visible) raf = requestAnimationFrame(draw);
    };

    const io = new IntersectionObserver(([e]) => {
      visible = e.isIntersecting;
      cancelAnimationFrame(raf);
      if (visible) raf = requestAnimationFrame(draw);
    });
    io.observe(canvas);
    // with animation off a new skin still has to repaint the one frame there is
    if (still) kick.current = () => void requestAnimationFrame(draw);

    return () => {
      io.disconnect();
      cancelAnimationFrame(raf);
    };
  }, [flip]);

  return <canvas ref={ref} className="wave" aria-hidden="true" />;
}
