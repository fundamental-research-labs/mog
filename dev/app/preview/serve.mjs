// Serve only the built app on loopback. Workbook bytes never go to this process.
import { createServer } from 'node:https';
import { readFileSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { extname } from 'node:path';

const port = 3917;
const host = '127.0.0.1';
const mime = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.wasm': 'application/wasm',
  '.ttf': 'font/ttf',
  '.woff2': 'font/woff2',
  '.woff': 'font/woff',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.xlsx': 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
};

createServer(
  {
    cert: readFileSync(new URL('./loopback.pem', import.meta.url)),
    key: readFileSync(new URL('./loopback-key.pem', import.meta.url)),
  },
  async (req, res) => {
    const route = req.url.split('?')[0];
    if (
      req.headers.host !== host + ':' + port ||
      !['GET', 'HEAD'].includes(req.method) ||
      !(route === '/' || /^\/assets\/[\w.-]+$/.test(route))
    ) {
      res.writeHead(404).end();
      return;
    }
    const asset = route === '/' ? '/index.html' : route;
    try {
      const bytes = await readFile(new URL('./dist' + asset, import.meta.url));
      res
        .writeHead(200, {
          'Content-Type': mime[extname(asset)] ?? 'application/octet-stream',
          'Cache-Control': 'no-store',
          'X-Content-Type-Options': 'nosniff',
          'Referrer-Policy': 'no-referrer',
          'Content-Security-Policy':
            "default-src 'self'; connect-src 'self'; img-src 'self' blob: data:; font-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        })
        .end(bytes);
    } catch {
      res.writeHead(404).end();
    }
  },
).listen(port, host, () => console.log('Mog is ready at https://' + host + ':' + port + '/'));
