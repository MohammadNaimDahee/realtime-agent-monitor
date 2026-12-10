import type { APIRoute } from 'astro';
import { absUrl } from '../lib/url';
import { CANONICAL_DESCRIPTION, NAME } from '../consts';
import { markdownForLlms } from '../lib/markdown';
import { docPath, sortedDocs } from '../lib/docs';

/** /llms-full.txt: every docs page concatenated as Markdown, generated at build time. */
export const GET: APIRoute = async ({ site }) => {
  if (!site) throw new Error('`site` must be set in astro.config.ts');
  const docs = await sortedDocs();
  const parts = [`# ${NAME}: full documentation`, '', `> ${CANONICAL_DESCRIPTION}`, ''];
  for (const d of docs) {
    parts.push(
      '---',
      '',
      `# ${d.data.title}`,
      '',
      `URL: ${absUrl(docPath(d), site)}`,
      ...(d.data.description ? [`Summary: ${d.data.description}`] : []),
      '',
      markdownForLlms(d.body ?? '', site),
      '',
    );
  }
  return new Response(parts.join('\n'), { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
};
