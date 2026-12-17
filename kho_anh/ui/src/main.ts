import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';

async function boot() {
  // Dev-only synthetic backend for visual checks in a plain browser (`pnpm dev`, then open `/?fixture`).
  // `import.meta.env.DEV` is statically false in `vite build`, so the fixture is not bundled.
  if (import.meta.env.DEV && new URLSearchParams(location.search).has('fixture')) {
    await import('./dev/fixture');
  }
  mount(App, { target: document.getElementById('app')! });
}

void boot();
