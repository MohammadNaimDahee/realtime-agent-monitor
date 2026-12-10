import { defineRouteMiddleware } from '@astrojs/starlight/route-data';
import { NAME, OG_IMAGE, OG_IMAGE_ALT, REPO_URL } from '../consts';
import { parseFaq, parseHowToSteps } from './markdown';
import { absUrl, withBase } from './url';

/** JSON for a `<script type="application/ld+json">`, safe against `</script>` in content. */
const ld = (data: unknown) => ({
  tag: 'script' as const,
  attrs: { type: 'application/ld+json' },
  content: JSON.stringify(data).replace(/</g, '\\u003c'),
});

export const onRequest = defineRouteMiddleware((context) => {
  const route = context.locals.starlightRoute;
  const site = context.site;
  if (!site) return;
  const { entry, head } = route;
  const pageUrl = new URL(context.url.pathname, site).href;
  const ogImage = absUrl(OG_IMAGE, site);

  head.push(
    { tag: 'meta', attrs: { property: 'og:image', content: ogImage } },
    { tag: 'meta', attrs: { property: 'og:image:width', content: '1200' } },
    { tag: 'meta', attrs: { property: 'og:image:height', content: '630' } },
    { tag: 'meta', attrs: { property: 'og:image:alt', content: OG_IMAGE_ALT } },
    { tag: 'meta', attrs: { name: 'twitter:title', content: entry.data.title } },
    { tag: 'meta', attrs: { name: 'twitter:image', content: ogImage } },
    { tag: 'meta', attrs: { name: 'twitter:image:alt', content: OG_IMAGE_ALT } },
  );
  if (entry.data.description) {
    head.push({ tag: 'meta', attrs: { name: 'twitter:description', content: entry.data.description } });
  }

  // Markdown version of this page for LLM crawlers (served by src/pages/[...slug].md.ts).
  if (entry.filePath?.endsWith('.md') && entry.id !== '404') {
    const mdPath = '/' + (entry.id.replace(/\/index$/, '') || 'index') + '.md';
    head.push({
      tag: 'link',
      attrs: { rel: 'alternate', type: 'text/markdown', href: withBase(mdPath), title: 'Markdown' },
    });
  }

  // BreadcrumbList: Home > Docs > Page.
  const crumbs = [
    { name: NAME, url: absUrl('/', site) },
    { name: 'Docs', url: absUrl('/docs/', site) },
  ];
  if (entry.id !== 'docs') crumbs.push({ name: entry.data.title, url: pageUrl });
  head.push(
    ld({
      '@context': 'https://schema.org',
      '@type': 'BreadcrumbList',
      itemListElement: crumbs.map((c, i) => ({ '@type': 'ListItem', position: i + 1, name: c.name, item: c.url })),
    }),
  );

  const body = entry.body ?? '';
  if (entry.data.faq) {
    const qas = parseFaq(body);
    if (qas.length) {
      head.push(
        ld({
          '@context': 'https://schema.org',
          '@type': 'FAQPage',
          mainEntity: qas.map((qa) => ({
            '@type': 'Question',
            name: qa.question,
            acceptedAnswer: { '@type': 'Answer', text: qa.answer },
          })),
        }),
      );
    }
  }

  if (entry.data.howto) {
    const steps = parseHowToSteps(body);
    if (steps.length) {
      head.push(
        ld({
          '@context': 'https://schema.org',
          '@type': 'HowTo',
          name: entry.data.title,
          description: entry.data.description,
          url: pageUrl,
          tool: [{ '@type': 'HowToTool', name: 'Rust (stable)' }, { '@type': 'HowToTool', name: 'Node.js 22+ and pnpm' }],
          step: steps.map((s, i) => ({
            '@type': 'HowToStep',
            position: i + 1,
            name: s.name,
            text: s.text,
            url: `${pageUrl}#${s.anchor}`,
          })),
          isPartOf: { '@type': 'SoftwareSourceCode', codeRepository: REPO_URL },
        }),
      );
    }
  }
});
