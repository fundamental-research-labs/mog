import { readFileSync } from 'node:fs';
import path from 'node:path';
import { defineConfig } from 'vite';
import svgr from 'vite-plugin-svgr';

// `MOG_PAGE=frame` builds the page another app embeds (`frame/`) instead of the preview.
const page = process.env.MOG_PAGE ?? 'preview';
const source = (file: string) => path.resolve(__dirname, '../..', file);

const wasm = source('compute/wasm/npm/compute_core_wasm.js');
// Refuse to serve the old binary after a legacy workspace rebuild.
if (!readFileSync(wasm, 'utf8').includes('export function compute_settle_for_store(')) {
  throw new Error('Build the 1.0 browser engine with bash dev/engine-v1/build.sh first.');
}

export default defineConfig({
  // The page that embeds the frame decides where its files are.
  base: page === 'frame' ? './' : '/',
  root: path.join(__dirname, page),
  publicDir: false,
  plugins: [svgr()],
  esbuild: { jsx: 'automatic' },
  // Resolve the generated JSX runtime in the first pass. Re-optimizing React
  // halfway through a cold page load can give hooks a different dispatcher.
  optimizeDeps: {
    include: ['react', 'react-dom/client', 'react/jsx-runtime', 'react/jsx-dev-runtime'],
  },
  resolve: {
    conditions: ['development', 'module', 'browser'],
    dedupe: ['react', 'react-dom'],
    alias: {
      '@mog-sdk/kernel/host-lifecycle-internal': source('kernel/src/host-lifecycle-internal.ts'),
      '@mog-sdk/kernel/app-api': source('kernel/src/api/app/index.ts'),
      '@mog-sdk/wasm': wasm,
    },
  },
  server: { host: '127.0.0.1', fs: { allow: [source('.')] }, hmr: false },
  build: {
    target: 'es2022',
    chunkSizeWarningLimit: 15000,
    reportCompressedSize: false,
    // A page that is copied into another app is a few files with fixed names.
    ...(page === 'frame' && {
      assetsInlineLimit: 0,
      rollupOptions: {
        output: {
          inlineDynamicImports: true,
          entryFileNames: 'assets/frame.js',
          assetFileNames: 'assets/[name][extname]',
        },
      },
    }),
  },
});
