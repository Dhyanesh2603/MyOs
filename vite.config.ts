import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath, URL } from 'node:url';

function parseIpv6Hextets(addr: string): number[] | null {
  let clean = addr;
  const v4Tail = clean.match(/^(.*:)(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (v4Tail) {
    const [, prefix, aS, bS, cS, dS] = v4Tail;
    const nums = [aS, bS, cS, dS].map(Number);
    if (nums.some((n) => n > 255)) return null;
    const [a, b, c, d] = nums as [number, number, number, number];
    clean = `${prefix}${((a << 8) | b).toString(16)}:${((c << 8) | d).toString(16)}`;
  }
  const halves = clean.split('::');
  if (halves.length > 2) return null;
  const left = halves[0] ? halves[0].split(':') : [];
  const right = halves.length === 2 && halves[1] ? halves[1].split(':') : [];
  const missing = 8 - (left.length + right.length);
  if ((halves.length === 1 && missing !== 0) || (halves.length === 2 && missing < 0)) {
    return null;
  }
  const parts = halves.length === 2 ? [...left, ...Array<string>(missing).fill('0'), ...right] : left;
  if (parts.length !== 8) return null;
  const hextets: number[] = [];
  for (const p of parts) {
    if (!/^[0-9a-f]{1,4}$/i.test(p)) return null;
    hextets.push(parseInt(p, 16));
  }
  return hextets;
}

function isGoogleHost(hostname: string): boolean {
  return /(^|\.)google\.[a-z.]+$/i.test(hostname);
}

function isPrivateOrLocalHost(host: string): boolean {
  const clean = host.replace(/^\[|\]$/g, '').toLowerCase().replace(/\.$/, '');
  if (
    clean === 'localhost' ||
    clean.endsWith('.localhost') ||
    clean.endsWith('.local') ||
    clean.endsWith('.internal') ||
    clean === '0.0.0.0'
  ) {
    return true;
  }

  const ipv4Match = clean.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (ipv4Match) {
    const [a, b, c, d] = ipv4Match.slice(1).map(Number) as [number, number, number, number];
    if (a > 255 || b > 255 || c > 255 || d > 255) return true;
    if (a === 0 || a === 10 || a === 127) return true;
    if (a === 169 && b === 254) return true;
    if (a === 172 && b >= 16 && b <= 31) return true;
    if (a === 192 && b === 168) return true;
    if (a === 100 && b >= 64 && b <= 127) return true;
    if (a >= 224) return true;
    return false;
  }

  if (clean.includes(':')) {
    const h = parseIpv6Hextets(clean);
    if (!h) return true;
    const [h0, h1, h2, h3, h4, h5, h6, h7] = h as [
      number, number, number, number, number, number, number, number,
    ];
    if (h0 === 0 && h1 === 0 && h2 === 0 && h3 === 0 && h4 === 0 && h5 === 0) return true;
    if (h0 === 0 && h1 === 0 && h2 === 0 && h3 === 0 && h4 === 0 && h5 === 0xffff) {
      const a = (h6 >> 8) & 0xff;
      const b = h6 & 0xff;
      const c = (h7 >> 8) & 0xff;
      const d = h7 & 0xff;
      return isPrivateOrLocalHost(`${a}.${b}.${c}.${d}`);
    }
    if (h0 === 0 && h1 === 0 && h2 === 0 && h3 === 0 && h4 === 0xffff && h5 === 0) return true;
    if (h0 === 0x0064 && h1 === 0xff9b && ((h2 === 0 && h3 === 0 && h4 === 0 && h5 === 0) || h2 === 0x0001)) {
      return true;
    }
    if (h0 === 0x2002 || (h0 === 0x2001 && h1 === 0)) return true;
    if ((h0 & 0xfe00) === 0xfc00) return true;
    if ((h0 & 0xffc0) === 0xfe80) return true;
    if ((h0 & 0xffc0) === 0xfec0) return true;
    if ((h0 & 0xff00) === 0xff00) return true;
  }

  return false;
}

class ProxyValidationError extends Error {
  status: number;
  constructor(message: string, status: number) {
    super(message);
    this.status = status;
  }
}

function validateProxyUrl(raw: string): URL {
  let parsed: URL;
  try {
    parsed = new URL(raw);
  } catch {
    throw new ProxyValidationError('Invalid target URL', 400);
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw new ProxyValidationError('Unsupported URL protocol', 403);
  }
  if (isPrivateOrLocalHost(parsed.hostname)) {
    throw new ProxyValidationError('Access to private or loopback hosts is blocked', 403);
  }
  return parsed;
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function safeJsString(value: string): string {
  return JSON.stringify(value)
    .replace(/</g, '\\u003c')
    .replace(/>/g, '\\u003e')
    .replace(/\u2028/g, '\\u2028')
    .replace(/\u2029/g, '\\u2029');
}

async function fetchValidated(
  initialUrl: string,
  headers: Record<string, string>,
  maxRedirects = 5
): Promise<{ resp: Response; finalUrl: string }> {
  let currentUrl = initialUrl;
  for (let hop = 0; hop <= maxRedirects; hop++) {
    const parsed = validateProxyUrl(currentUrl);
    if (isGoogleHost(parsed.hostname)) {
      parsed.searchParams.set('igu', '1');
    }
    const targetHref = parsed.toString();
    const resp = await fetch(targetHref, {
      headers,
      redirect: 'manual',
      signal: AbortSignal.timeout(15000),
    });
    if (resp.status >= 300 && resp.status < 400) {
      const location = resp.headers.get('location');
      if (!location) {
        return { resp, finalUrl: targetHref };
      }
      void resp.body?.cancel();
      if (hop === maxRedirects) {
        throw new Error('Too many redirects');
      }
      try {
        currentUrl = new URL(location, targetHref).toString();
      } catch {
        throw new ProxyValidationError('Invalid redirect location', 502);
      }
      continue;
    }
    return { resp, finalUrl: targetHref };
  }
  throw new Error('Too many redirects');
}

function flowOsBrowserProxyPlugin(): Plugin {
  return {
    name: 'flowos-browser-proxy',
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        if (!req.url) return next();

        // 1. YouTube Live Search API: /api/youtube/search?q=...
        if (req.url.startsWith('/api/youtube/search')) {
          try {
            const urlObj = new URL(req.url, 'http://localhost:3000');
            const query = urlObj.searchParams.get('q') || '';
            const ytResp = await fetch(
              `https://www.youtube.com/results?search_query=${encodeURIComponent(query)}`,
              {
                headers: {
                  'User-Agent':
                    'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36',
                  'Accept-Language': 'en-US,en;q=0.9',
                },
              }
            );
            const html = await ytResp.text();
            const match = html.match(/ytInitialData\s*=\s*({.+?});<\/script>/s);
            let videos: Array<{ id: string; title: string; channel: string; thumbnail: string }> = [];
            if (match && match[1]) {
              try {
                const data = JSON.parse(match[1]);
                const contents =
                  data?.contents?.twoColumnSearchResultsRenderer?.primaryContents?.sectionListRenderer
                    ?.contents?.[0]?.itemSectionRenderer?.contents || [];
                videos = contents
                  .filter((c: any) => c.videoRenderer && c.videoRenderer.videoId)
                  .map((c: any) => ({
                    id: c.videoRenderer.videoId,
                    title: c.videoRenderer.title?.runs?.[0]?.text || 'YouTube Video',
                    channel: c.videoRenderer.ownerText?.runs?.[0]?.text || '',
                    thumbnail:
                      c.videoRenderer.thumbnail?.thumbnails?.slice(-1)[0]?.url ||
                      `https://i.ytimg.com/vi/${c.videoRenderer.videoId}/hqdefault.jpg`,
                  }));
              } catch {
                // fallback
              }
            }

            // Fallback regex if ytInitialData parse fails
            if (videos.length === 0) {
              const regex = /\/watch\?v=([a-zA-Z0-9_-]{11})/g;
              const seen = new Set<string>();
              let m: RegExpExecArray | null;
              while ((m = regex.exec(html)) !== null && videos.length < 15) {
                const vid = m[1];
                if (vid && !seen.has(vid)) {
                  seen.add(vid);
                  videos.push({
                    id: vid,
                    title: `YouTube Video (${vid})`,
                    channel: 'YouTube',
                    thumbnail: `https://i.ytimg.com/vi/${vid}/hqdefault.jpg`,
                  });
                }
              }
            }

            res.writeHead(200, {
              'Content-Type': 'application/json',
              'Access-Control-Allow-Origin': '*',
            });
            res.end(JSON.stringify({ success: true, videos }));
            return;
          } catch (err: any) {
            res.writeHead(500, { 'Content-Type': 'application/json', 'Access-Control-Allow-Origin': '*' });
            res.end(JSON.stringify({ success: false, error: err.message, videos: [] }));
            return;
          }
        }

        // 2. Universal Unblock Proxy: /api/proxy?url=...
        const reqUrlObj = new URL(req.url, `http://${req.headers.host || 'localhost:3000'}`);
        if (reqUrlObj.pathname === '/api/proxy') {
          if (req.method === 'OPTIONS') {
            res.writeHead(204, {
              'Access-Control-Allow-Origin': '*',
              'Access-Control-Allow-Methods': 'GET, POST, OPTIONS',
              'Access-Control-Allow-Headers': '*',
            });
            res.end();
            return;
          }
          try {
            const targetUrl = reqUrlObj.searchParams.get('url');
            if (!targetUrl) {
              res.writeHead(400, { 'Content-Type': 'text/plain' });
              res.end('Missing url parameter');
              return;
            }

            const { resp: proxyResp, finalUrl } = await fetchValidated(targetUrl, {
              'User-Agent':
                'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36',
              Accept: 'text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8',
              'Accept-Language': 'en-US,en;q=0.9',
            });

            const rawContentType = proxyResp.headers.get('content-type') || 'text/html';
            const contentTypeLower = rawContentType.toLowerCase();

            const headers: Record<string, string> = {
              'Content-Type': rawContentType,
              'Access-Control-Allow-Origin': '*',
              'Access-Control-Allow-Methods': 'GET, POST, OPTIONS',
              'Access-Control-Allow-Headers': '*',
            };

            if (proxyResp.status === 204 || proxyResp.status === 205 || proxyResp.status === 304) {
              res.writeHead(proxyResp.status, headers);
              res.end();
              return;
            }

            if (
              contentTypeLower.includes('text/html') ||
              contentTypeLower.includes('application/xhtml+xml') ||
              contentTypeLower.includes('image/svg+xml')
            ) {
              headers['Content-Security-Policy'] =
                'sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox';
            }

            if (contentTypeLower.includes('text/html')) {
              let html = await proxyResp.text();
              const baseHref = proxyResp.url || finalUrl;
              const baseTag = `<base href="${escapeHtml(baseHref)}">`;
              const proxyOrigin = reqUrlObj.origin;

              // Client-side interceptor: ensures link clicks and form submissions route back through /api/proxy
              const interceptorScript = `
<script data-flowos-interceptor="true">
(function() {
  if (window.__flowos_proxy_active) return;
  window.__flowos_proxy_active = true;

  var currentBase = ${safeJsString(baseHref)};
  var proxyOrigin = ${safeJsString(proxyOrigin)};

  function toProxy(raw) {
    try {
      if (!raw) return raw;
      var str = String(raw).trim();
      var lower = str.toLowerCase();
      if (lower.startsWith('javascript:') || lower.startsWith('data:') || lower.startsWith('blob:') || lower.startsWith('mailto:') || lower.startsWith('tel:') || str.startsWith('#')) {
        return raw;
      }
      var targetObj = new URL(str, currentBase);
      if (targetObj.origin === proxyOrigin && targetObj.pathname.startsWith('/api/proxy')) {
        return targetObj.href;
      }
      // Rewriting YouTube video links
      if (/(^|\\.)youtube\\.com$/i.test(targetObj.hostname) && targetObj.searchParams.has('v')) {
        var v = targetObj.searchParams.get('v') || '';
        return 'https://www.youtube.com/embed/' + encodeURIComponent(v) + '?autoplay=1&enablejsapi=1&rel=0';
      }
      return proxyOrigin + '/api/proxy?url=' + encodeURIComponent(targetObj.href);
    } catch (e) {
      return raw;
    }
  }

  // Intercept all link clicks in capture phase
  document.addEventListener('click', function(e) {
    var a = e.target && e.target.closest ? e.target.closest('a') : null;
    if (!a) return;
    var href = a.getAttribute('href');
    if (!href || href.startsWith('#') || href.trim().toLowerCase().startsWith('javascript:')) return;

    var proxied = toProxy(href);
    if (proxied && proxied !== href) {
      if (a.getAttribute('target') === '_blank') {
        a.href = proxied;
        return;
      }
      e.preventDefault();
      e.stopImmediatePropagation();
      try {
        var resolved = new URL(href, currentBase).href;
        window.parent.postMessage({ type: 'flowos:browser:navigate', url: resolved }, '*');
      } catch (err) {}
      window.location.href = proxied;
    }
  }, true);

  // Intercept all form submissions (e.g. Google Search, DuckDuckGo search) in capture phase
  document.addEventListener('submit', function(e) {
    var form = e.target;
    if (!form) return;
    var rawAction = form.getAttribute('action') || '';
    var method = (form.method || 'GET').toUpperCase();

    if (method === 'GET') {
      e.preventDefault();
      e.stopImmediatePropagation();

      try {
        var formData = new FormData(form);
        var params = new URLSearchParams();
        formData.forEach(function(val, key) {
          params.append(key, String(val));
        });

        var actionObj = new URL(rawAction || currentBase, currentBase);
        actionObj.search = params.toString();
        var finalUrl = actionObj.href;

        if (/(^|\\.)google\\.[a-z.]+$/i.test(actionObj.hostname) && (actionObj.pathname === '/search' || actionObj.pathname.startsWith('/search') || rawAction.includes('search'))) {
          actionObj.searchParams.set('igu', '1');
          finalUrl = actionObj.href;
        }

        window.parent.postMessage({ type: 'flowos:browser:navigate', url: finalUrl }, '*');
        window.location.href = toProxy(finalUrl);
      } catch (err) {}
    } else {
      form.action = toProxy(rawAction || currentBase);
    }
  }, true);
})();
</script>`;

              const headRegex = /<head(?:\s[^>]*)?>/i;
              if (headRegex.test(html)) {
                html = html.replace(headRegex, (match) => `${match}${baseTag}${interceptorScript}`);
              } else {
                html = `${baseTag}${interceptorScript}${html}`;
              }

              // Strip frame busters without corrupting substrings like stop.location or .href
              html = html.replace(/\b(?:window\.)?top\.location(?:\.href)?\s*=\s*(?:self\.location|location)(?:\.href)?/gi, 'void 0');

              res.writeHead(proxyResp.status, headers);
              res.end(html);
              return;
            }

            const arrayBuffer = await proxyResp.arrayBuffer();
            res.writeHead(proxyResp.status, headers);
            res.end(Buffer.from(arrayBuffer));
            return;
          } catch (err: any) {
            const status = err instanceof ProxyValidationError ? err.status : 502;
            const safeMsg = escapeHtml(String(err?.message || 'Unknown proxy error'));
            res.writeHead(status, { 'Content-Type': 'text/html; charset=utf-8', 'Access-Control-Allow-Origin': '*' });
            res.end(
              `<!DOCTYPE html><html><body style="background:#0b0f17;color:#f87171;font-family:sans-serif;padding:30px;"><h3>Proxy Navigation Error</h3><p>${safeMsg}</p></body></html>`
            );
            return;
          }
        }

        next();
      });
    },
  };
}

// https://vitejs.dev/config/
export default defineConfig({
  plugins: [react(), flowOsBrowserProxyPlugin()],
  resolve: {
    alias: {
      '@core': fileURLToPath(new URL('./src/core', import.meta.url)),
      '@shell': fileURLToPath(new URL('./src/shell', import.meta.url)),
      '@design': fileURLToPath(new URL('./src/design', import.meta.url)),
      '@apps': fileURLToPath(new URL('./src/apps', import.meta.url)),
      '@contracts': fileURLToPath(new URL('./src/contracts', import.meta.url)),
    },
  },
  server: {
    port: 3000,
    open: false,
  },
});
