/**
 * The site can live at a domain root (`/`) or under a folder (GitHub Pages project sites serve
 * it at `/<repo>/`). Every site-relative path goes through these helpers so links, canonical
 * URLs, llms.txt and the sitemap stay correct either way. `base` is set in astro.config.ts.
 */
const BASE = import.meta.env.BASE_URL.replace(/\/$/, '');

/** `/docs/faq/` -> `/realtime-agent-monitor/docs/faq/` (unchanged at a domain root). */
export const withBase = (path: string): string =>
  path.startsWith('/') && !path.startsWith('//') && !path.startsWith(`${BASE}/`) ? `${BASE}${path}` : path;

/** Absolute URL of a site-relative path. */
export const absUrl = (path: string, site: URL): string => new URL(withBase(path), site).href;
