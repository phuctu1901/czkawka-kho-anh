// Minimal hash router: "#/albums/12?x=1" → { segments: ["albums", "12"], query }.

function parse(hash: string) {
  const raw = hash.replace(/^#/, '') || '/photos';
  const [path, qs = ''] = raw.split('?');
  const segments = path.split('/').filter(Boolean).map(decodeURIComponent);
  return { segments: segments.length ? segments : ['photos'], query: new URLSearchParams(qs) };
}

class Router {
  segments = $state<string[]>(['photos']);
  query = $state(new URLSearchParams());

  constructor() {
    if (typeof window === 'undefined') return;
    this.sync();
    window.addEventListener('hashchange', () => this.sync());
  }

  private sync() {
    const r = parse(location.hash);
    this.segments = r.segments;
    this.query = r.query;
  }

  get section(): string {
    return this.segments[0];
  }

  navigate(path: string) {
    const target = path.startsWith('#') ? path : `#${path}`;
    if (location.hash !== target) location.hash = target;
  }
}

export const router = new Router();

export function href(path: string): string {
  return `#${path}`;
}
