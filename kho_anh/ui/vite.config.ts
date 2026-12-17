import { defineConfig, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { fixtureMediaSvg } from './src/dev/fixture-shared.ts';

/**
 * Dev-only: serves synthetic placeholder images for `?fixture` mode at `/__fixture/<kind>/<id>`.
 * `apply: 'serve'` keeps it out of `vite build`.
 */
function fixtureMedia(): Plugin {
  return {
    name: 'kho-anh-fixture-media',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use('/__fixture/', (req, res) => {
        const [kind, rawId] = (req.url ?? '').replace(/^\//, '').split('?')[0].split('/');
        const svg = fixtureMediaSvg(kind, Number(rawId));
        if (!svg) {
          res.statusCode = 404;
          res.end();
          return;
        }
        res.setHeader('Content-Type', 'image/svg+xml');
        res.setHeader('Cache-Control', 'max-age=3600');
        res.end(svg);
      });
    },
  };
}

// https://v2.tauri.app/start/frontend/vite/
export default defineConfig({
  plugins: [svelte(), fixtureMedia()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: 'localhost',
  },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  build: {
    outDir: 'dist',
    target: 'safari16',
    sourcemap: false,
    chunkSizeWarningLimit: 800,
  },
});
