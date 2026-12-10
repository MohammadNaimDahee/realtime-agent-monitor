import { getCollection, type CollectionEntry } from 'astro:content';

export type DocEntry = CollectionEntry<'docs'>;

export const SECTION_ORDER = ['Docs', 'Agents', 'Features', 'Trust'] as const;

/** Site-relative URL of a docs entry (`docs/agents/claude-code` -> `/docs/agents/claude-code/`). */
export const docPath = (entry: DocEntry) => `/${entry.id}/`;

/** Site-relative URL of the Markdown version of a docs entry. */
export const docMarkdownPath = (entry: DocEntry) => `/${entry.id}.md`;

/** All published docs, in llms.txt section order, then by `order`. */
export async function sortedDocs(): Promise<DocEntry[]> {
  const docs = await getCollection('docs', (e) => !e.data.draft && e.id !== '404');
  return docs.sort(
    (a, b) =>
      SECTION_ORDER.indexOf(a.data.llmsSection) - SECTION_ORDER.indexOf(b.data.llmsSection) ||
      a.data.order - b.data.order ||
      a.id.localeCompare(b.id),
  );
}
