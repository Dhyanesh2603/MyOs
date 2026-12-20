export const config = {
  runtime: 'edge',
};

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
    // ::/96 (covers ::, ::1, and deprecated IPv4-compatible)
    if (h0 === 0 && h1 === 0 && h2 === 0 && h3 === 0 && h4 === 0 && h5 === 0) return true;
    // ::ffff:0:0/96 (IPv4-mapped)
    if (h0 === 0 && h1 === 0 && h2 === 0 && h3 === 0 && h4 === 0 && h5 === 0xffff) {
      const a = (h6 >> 8) & 0xff;
      const b = h6 & 0xff;
      const c = (h7 >> 8) & 0xff;
      const d = h7 & 0xff;
      return isPrivateOrLocalHost(`${a}.${b}.${c}.${d}`);
    }
    // ::ffff:0:0:0/96 (IPv4-translated)
    if (h0 === 0 && h1 === 0 && h2 === 0 && h3 === 0 && h4 === 0xffff && h5 === 0) return true;
    // 64:ff9b::/96 and 64:ff9b:1::/48 (NAT64)
    if (h0 === 0x0064 && h1 === 0xff9b && ((h2 === 0 && h3 === 0 && h4 === 0 && h5 === 0) || h2 === 0x0001)) {
      return true;
    }
    // 2002::/16 (6to4) and 2001::/32 (Teredo)
    if (h0 === 0x2002 || (h0 === 0x2001 && h1 === 0)) return true;
    // fc00::/7 (ULA), fe80::/10 (link-local), fec0::/10 (site-local), ff00::/8 (multicast)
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

export default async function handler(req: Request) {
  if (req.method === 'OPTIONS') {
    return new Response(null, {
      status: 204,
      headers: {
        'Access-Control-Allow-Origin': '*',
        'Access-Control-Allow-Methods': 'GET, POST, OPTIONS',
        'Access-Control-Allow-Headers': '*',
      },
    });
  }

  const url = new URL(req.url);
  const target = url.searchParams.get('url');

  if (!target) {
    return new Response('Missing url parameter', { status: 400 });
  }

  try {
    const { resp, finalUrl } = await fetchValidated(target, {
      'User-Agent':
        'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36',
      Accept: 'text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8',
      'Accept-Language': 'en-US,en;q=0.9',
    });

    const contentType = resp.headers.get('content-type') || 'text/html';
    const contentTypeLower = contentType.toLowerCase();
    const newHeaders = new Headers();
    newHeaders.set('Content-Type', contentType);
    newHeaders.set('Access-Control-Allow-Origin', '*');
    newHeaders.set('Access-Control-Allow-Methods', 'GET, POST, OPTIONS');
    newHeaders.set('Access-Control-Allow-Headers', '*');

    // Handle null-body status codes cleanly (204, 205, 304)
    if (resp.status === 204 || resp.status === 205 || resp.status === 304) {
      return new Response(null, { status: resp.status, headers: newHeaders });
    }

    // Isolate proxied HTML/XHTML/SVG in an opaque sandbox so remote scripts cannot read Onyx OS storage
    if (
      contentTypeLower.includes('text/html') ||
      contentTypeLower.includes('application/xhtml+xml') ||
      contentTypeLower.includes('image/svg+xml')
    ) {
      newHeaders.set(
        'Content-Security-Policy',
        'sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox'
      );
    }

    if (contentTypeLower.includes('text/html')) {
      let html = await resp.text();
      const baseHref = resp.url || finalUrl;
      const baseTag = `<base href="${escapeHtml(baseHref)}">`;
      const proxyOrigin = url.origin;

      // Interceptor script to route relative links and forms back through /api/proxy
      const interceptor = `
<script data-onyx-interceptor="true">
(function() {
  if (window.__onyx_proxy_active) return;
  window.__onyx_proxy_active = true;
  var currentBase = ${safeJsString(baseHref)};
  var proxyOrigin = ${safeJsString(proxyOrigin)};
  function toProxy(raw) {
    try {
      if (!raw) return raw;
      var str = String(raw).trim();
      var lower = str.toLowerCase();
      if (lower.startsWith('javascript:') || lower.startsWith('data:') || lower.startsWith('blob:') || lower.startsWith('mailto:') || lower.startsWith('tel:') || str.startsWith('#')) return raw;
      var obj = new URL(str, currentBase);
      if (obj.origin === proxyOrigin && obj.pathname.startsWith('/api/proxy')) return obj.href;
      if (/(^|\\.)youtube\\.com$/i.test(obj.hostname) && obj.searchParams.has('v')) {
        return 'https://www.youtube.com/embed/' + encodeURIComponent(obj.searchParams.get('v') || '') + '?autoplay=1&enablejsapi=1&rel=0';
      }
      return proxyOrigin + '/api/proxy?url=' + encodeURIComponent(obj.href);
    } catch (e) { return raw; }
  }
  document.addEventListener('click', function(e) {
    var a = e.target && e.target.closest ? e.target.closest('a') : null;
    if (!a) return;
    var href = a.getAttribute('href');
    if (!href || href.startsWith('#') || href.trim().toLowerCase().startsWith('javascript:')) return;
    var proxied = toProxy(href);
    if (proxied && proxied !== href) {
      if (a.getAttribute('target') === '_blank') { a.href = proxied; return; }
      e.preventDefault();
      e.stopImmediatePropagation();
      try {
        var resolved = new URL(href, currentBase).href;
        window.parent.postMessage({ type: 'onyx:browser:navigate', url: resolved }, '*');
        window.parent.postMessage({ type: 'flowos:browser:navigate', url: resolved }, '*');
      } catch (err) {}
      window.location.href = proxied;
    }
  }, true);

  // Intercept form submissions (e.g. search forms)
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
        formData.forEach(function(val, key) { params.append(key, String(val)); });
        var actionObj = new URL(rawAction || currentBase, currentBase);
        actionObj.search = params.toString();
        var finalUrl = actionObj.href;
        if (/(^|\\.)google\\.[a-z.]+$/i.test(actionObj.hostname) && (actionObj.pathname === '/search' || actionObj.pathname.startsWith('/search') || rawAction.includes('search'))) {
          actionObj.searchParams.set('igu', '1');
          finalUrl = actionObj.href;
        }
        window.parent.postMessage({ type: 'onyx:browser:navigate', url: finalUrl }, '*');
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
        html = html.replace(headRegex, (match) => `${match}${baseTag}${interceptor}`);
      } else {
        html = `${baseTag}${interceptor}${html}`;
      }

      // Remove frame busting code without corrupting substrings like stop.location or .href
      html = html.replace(/\b(?:window\.)?top\.location(?:\.href)?\s*=\s*(?:self\.location|location)(?:\.href)?/gi, 'void 0');

      return new Response(html, { status: resp.status, headers: newHeaders });
    }

    return new Response(resp.body, { status: resp.status, headers: newHeaders });
  } catch (err: any) {
    const status = err instanceof ProxyValidationError ? err.status : 502;
    const safeMsg = escapeHtml(String(err?.message || 'Unknown proxy error'));
    return new Response(
      `<!DOCTYPE html><html><body style="background:#0b0f17;color:#f87171;font-family:sans-serif;padding:30px;"><h3>Proxy Navigation Error</h3><p>${safeMsg}</p></body></html>`,
      { status, headers: { 'Content-Type': 'text/html; charset=utf-8' } }
    );
  }
}
