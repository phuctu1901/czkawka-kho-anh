// Dev-only helpers shared by the fixture backend (browser) and the fixture media middleware
// (vite.config.ts, `apply: 'serve'`). Synthetic placeholders only — no real photos.

/** Deterministic pseudo-random number in [0, 1) for (id, salt). */
export function rand(id: number, salt = 0): number {
  let x = (id * 374761393 + salt * 668265263) | 0;
  x = Math.imul(x ^ (x >>> 13), 1274126177);
  x ^= x >>> 16;
  return (x >>> 0) / 4294967296;
}

const SHAPES: [number, number][] = [
  [4032, 3024],
  [3024, 4032],
  [4032, 3024],
  [1920, 1080],
  [1080, 1920],
  [3000, 3000],
  [4000, 2250],
  [1080, 1350],
  [6000, 2000],
];

export function fixtureDims(id: number): [number, number] {
  return SHAPES[Math.floor(rand(id, 1) * SHAPES.length)];
}

export function fixtureIsVideo(id: number): boolean {
  return rand(id, 2) < 0.05;
}

export function fixtureMediaSvg(kind: string, id: number): string | null {
  if (!Number.isFinite(id) || id <= 0) return null;
  if (kind === 'original' && fixtureIsVideo(id)) return null; // no synthetic video
  const hue = Math.floor(rand(id, 3) * 360);
  if (kind === 'face') {
    return `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160" viewBox="0 0 160 160">
<rect width="160" height="160" fill="hsl(${hue},35%,55%)"/>
<circle cx="80" cy="64" r="30" fill="hsl(${hue},35%,80%)"/>
<ellipse cx="80" cy="150" rx="52" ry="44" fill="hsl(${hue},35%,80%)"/>
</svg>`;
  }
  const [w, h] = fixtureDims(id);
  const scale = kind === 'thumb' ? 360 / Math.min(w, h) : 2048 / Math.max(w, h);
  const W = Math.round(w * scale);
  const H = Math.round(h * scale);
  const fs = Math.round(Math.min(W, H) / 5);
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="hsl(${hue},55%,62%)"/><stop offset="1" stop-color="hsl(${(hue + 50) % 360},55%,38%)"/>
</linearGradient></defs>
<rect width="${W}" height="${H}" fill="url(#g)"/>
<circle cx="${W * 0.75}" cy="${H * 0.28}" r="${Math.min(W, H) * 0.12}" fill="rgba(255,255,255,0.55)"/>
<path d="M0 ${H} L${W * 0.35} ${H * 0.55} L${W * 0.55} ${H * 0.75} L${W * 0.72} ${H * 0.6} L${W} ${H} Z" fill="rgba(0,0,0,0.25)"/>
<text x="${W / 2}" y="${H / 2}" font-family="sans-serif" font-size="${fs}" font-weight="700" fill="rgba(255,255,255,0.85)" text-anchor="middle" dominant-baseline="middle">${id}</text>
</svg>`;
}
