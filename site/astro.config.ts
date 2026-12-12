import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { NAME, REPO_URL, TAGLINE } from './src/consts';

const SITE = 'https://fleetperch.com';
// '' at the domain root. To serve under a sub-path again, set it to e.g. '/docs-preview'.
const BASE = '';

/** Docs are written with site-relative links (`/docs/faq/`); prefix them with BASE. */
function prefixBase() {
  const visit = (node: { type?: string; tagName?: string; properties?: Record<string, unknown>; children?: unknown[] }) => {
    const href = node.type === 'element' && node.tagName === 'a' ? node.properties?.href : undefined;
    if (typeof href === 'string' && href.startsWith('/') && !href.startsWith('//') && !href.startsWith(`${BASE}/`)) {
      node.properties!.href = BASE + href;
    }
    node.children?.forEach((c) => visit(c as typeof node));
  };
  return visit;
}

export default defineConfig({
  // Served by Render (static site "fleetperch") at https://fleetperch.com. The old GitHub Pages address
  // redirects here (.github/workflows/site.yml). Canonical URLs, the sitemap, robots.txt,
  // llms.txt, llms-full.txt, Open Graph tags and JSON-LD all derive from these two values.
  site: SITE,
  base: BASE || '/',
  markdown: { rehypePlugins: BASE ? [prefixBase] : [] },
  trailingSlash: 'ignore',
  integrations: [
    starlight({
      title: NAME,
      description: TAGLINE,
      favicon: '/favicon.svg',
      logo: { src: './src/assets/logo.svg', alt: '' },
      social: [{ icon: 'github', label: 'GitHub', href: REPO_URL }],
      customCss: ['./src/styles/starlight.css'],
      // Adds Open Graph images, JSON-LD (BreadcrumbList, FAQPage, HowTo) and Markdown alternates.
      routeMiddleware: './src/lib/route-middleware.ts',
      lastUpdated: false,
      sidebar: [
        {
          label: 'Start here',
          items: [
            { label: 'Overview', link: '/docs/' },
            { label: 'Getting started', link: '/docs/getting-started/' },
            { label: 'Commands', link: '/docs/commands/' },
            { label: 'FAQ', link: '/docs/faq/' },
          ],
        },
        { label: 'Agents', items: [{ autogenerate: { directory: 'docs/agents' } }] },
        {
          label: 'Features',
          items: [
            { label: 'Attention inbox and rules', link: '/docs/attention-inbox/' },
            { label: 'Approve or deny from the dashboard', link: '/docs/approvals/' },
            { label: 'Phone, Slack and Discord notifications', link: '/docs/notifications/' },
            { label: 'Subagents', link: '/docs/subagents/' },
            { label: 'Choosing what to monitor', link: '/docs/choosing-what-to-monitor/' },
            { label: 'Terminal dashboard (TUI)', link: '/docs/terminal-dashboard/' },
            { label: 'OpenTelemetry (OTLP)', link: '/docs/opentelemetry/' },
          ],
        },
        {
          label: 'Trust',
          items: [
            { label: 'Privacy and security', link: '/docs/privacy-security/' },
            { label: 'Alternatives and comparison', link: '/docs/alternatives/' },
          ],
        },
      ],
    }),
  ],
});
