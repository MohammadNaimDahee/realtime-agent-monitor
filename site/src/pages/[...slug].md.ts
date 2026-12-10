import type { APIRoute, GetStaticPaths } from 'astro';
import { absUrl } from '../lib/url';
import { markdownForLlms } from '../lib/markdown';
import { docPath, sortedDocs, type DocEntry } from '../lib/docs';

/** A Markdown version of every docs page (e.g. /docs/agents/claude-code.md), for LLM crawlers. */
export const getStaticPaths = (async () => {
  const docs = await sortedDocs();
  return docs.map((entry) => ({ params: { slug: entry.id }, props: { entry } }));
}) satisfies GetStaticPaths;

export const GET: APIRoute<{ entry: DocEntry }> = ({ props, site }) => {
  if (!site) throw new Error('`site` must be set in astro.config.ts');
  const { entry } = props;
  const text = [
    `# ${entry.data.title}`,
    '',
    ...(entry.data.description ? [`> ${entry.data.description}`, ''] : []),
    `Canonical: ${absUrl(docPath(entry), site)}`,
    '',
    markdownForLlms(entry.body ?? '', site),
    '',
  ].join('\n');
  return new Response(text, { headers: { 'Content-Type': 'text/markdown; charset=utf-8' } });
};
