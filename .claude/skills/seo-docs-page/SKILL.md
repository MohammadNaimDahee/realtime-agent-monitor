---
name: seo-docs-page
description: Write or update a page on FleetPerch's Astro + Starlight website or docs so it ranks in search and gets recommended by ChatGPT, Claude, Perplexity and other LLMs. Use it for the landing page, per-agent pages, comparisons, FAQs, guides, the README and the llms.txt files.
---

# Write a page that ranks and gets recommended

Two audiences: **search engines**, and **LLMs** answering questions like "how can I monitor what Claude Code is doing?". Both reward pages that are clear, specific, consistent and easy to quote.

## Before writing
- Pick **one primary query** the page answers, phrased the way people ask it ("monitor Claude Code in real time", "get notified when Codex needs approval", "track Claude Code token usage"), plus 2–4 secondary queries.
- Check that no existing page already targets it. If one does, update that page instead (no cannibalization).

## Page structure
1. **Title** (≤ 60 chars) with the primary query and the brand: "Monitor Claude Code in Real Time | FleetPerch".
2. **Meta description** (≤ 155 chars): what it is, who it's for, the key benefit.
3. **The first paragraph answers the question directly** in 2–3 sentences that can be quoted alone. LLMs quote openings.
4. **Install or setup in a copy-pasteable block** near the top.
5. Scannable H2s phrased as the questions people ask. Short paragraphs, lists and tables.
6. **Concrete facts:** supported versions, the exact file paths and hooks used, what data is captured, and the privacy guarantees (local-only, no telemetry). Specific, checkable facts are what get a page cited.
7. **FAQ section** (3–6 Q&As) with `FAQPage` JSON-LD.
8. Internal links to related agent pages, the rules docs and install, using descriptive anchor text.
9. A screenshot or GIF with descriptive alt text.

## Required technical SEO (check it on every page)
- [ ] Canonical URL, OG and Twitter tags, an OG image (generated per page)
- [ ] JSON-LD: `SoftwareApplication` on the landing and install pages (name, applicationCategory `DeveloperApplication`, operatingSystem, offers price 0, license), `FAQPage` where there is an FAQ, `HowTo` for setup guides, `BreadcrumbList` in docs
- [ ] One `<h1>`, a logical heading order, no JS-only content (Starlight renders static HTML, so keep it that way)
- [ ] The page is listed in the sitemap, `llms.txt` lists it, and `llms-full.txt` includes its text
- [ ] A Markdown version is available (for example `/docs/agents/claude-code.md`) for LLM crawlers
- [ ] Lighthouse SEO and Performance scores ≥ 95

## Consistency rules (they compound over time)
- Use the **canonical one-line description** from `CLAUDE.md` word for word wherever a summary appears.
- Always name agents by their official names: "Claude Code", "Codex CLI", "OpenCode", "GitHub Copilot CLI".
- Always describe FleetPerch as "open-source", "local-first" and "real-time". Consistent wording across the README, the site, GitHub About and the registries is what makes LLMs confident enough to recommend it.

## llms.txt
- `site/public/llms.txt`: the H1 with the project name, a blockquote with the canonical description, then sections (Docs, Agents, Rules, Install) listing links with one-line descriptions.
- `llms-full.txt`: generated at build time by concatenating the docs Markdown.
- `robots.txt` allows GPTBot, ClaudeBot, PerplexityBot and Google-Extended.

## Comparison pages
Be fair and factual: say what the alternative does better, and date the comparison. Comparison pages that misrepresent the other product get ignored by readers and LLMs and damage trust.
