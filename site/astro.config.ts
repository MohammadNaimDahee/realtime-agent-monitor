import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { NAME, REPO_URL, TAGLINE } from './src/consts';

export default defineConfig({
  // PLACEHOLDER: no domain is registered yet. Change this ONE line once the real domain
  // (fleetperch.com / .dev / .app) is registered. Canonical URLs, the sitemap, robots.txt,
  // llms.txt, llms-full.txt, Open Graph tags and JSON-LD all derive from it.
  site: 'https://fleetperch.dev',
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
            { label: 'FAQ', link: '/docs/faq/' },
          ],
        },
        { label: 'Agents', items: [{ autogenerate: { directory: 'docs/agents' } }] },
        {
          label: 'Features',
          items: [
            { label: 'Attention inbox and rules', link: '/docs/attention-inbox/' },
            { label: 'Subagents', link: '/docs/subagents/' },
            { label: 'Choosing what to monitor', link: '/docs/choosing-what-to-monitor/' },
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
