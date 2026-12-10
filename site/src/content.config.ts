import { defineCollection } from 'astro:content';
import { z } from 'astro/zod';
import { docsLoader } from '@astrojs/starlight/loaders';
import { docsSchema } from '@astrojs/starlight/schema';

export const collections = {
  docs: defineCollection({
    loader: docsLoader(),
    schema: docsSchema({
      extend: z.object({
        /** Emit FAQPage JSON-LD built from the page's `### Question?` headings. */
        faq: z.boolean().default(false),
        /** Emit HowTo JSON-LD built from the page's `## Step N: …` headings. */
        howto: z.boolean().default(false),
        /** Order and grouping in llms.txt. */
        llmsSection: z.enum(['Docs', 'Agents', 'Features', 'Trust']).default('Docs'),
        /** Sort key inside an llms.txt section. */
        order: z.number().default(100),
      }),
    }),
  }),
};
