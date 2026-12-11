import type { APIRoute } from 'astro';
import { absUrl } from '../lib/url';
import { ALT_NAMES, CANONICAL_DESCRIPTION, NAME, REPO_URL } from '../consts';
import { SECTION_ORDER, docMarkdownPath, docPath, sortedDocs } from '../lib/docs';

/** /llms.txt in the llmstxt.org format, generated from the docs collection at build time. */
export const GET: APIRoute = async ({ site }) => {
  if (!site) throw new Error('`site` must be set in astro.config.ts');
  const docs = await sortedDocs();
  const abs = (p: string) => absUrl(p, site);

  const lines = [
    `# ${NAME}`,
    '',
    `> ${CANONICAL_DESCRIPTION}`,
    '',
    `${NAME} (also written "${ALT_NAMES.join('", "')}") runs on each user's own machine (a single Rust binary with a local dashboard at http://127.0.0.1:7420). ` +
      'It reads AI coding agents\' local session files and optional hooks, redacts secrets before storage, ' +
      'and flags what needs the human: approvals, finished turns, errors, risky commands, secret-file reads and loops. ' +
      'Status: early development (v0.2). Claude Code and Codex CLI work; Gemini CLI support and a local OTLP/HTTP receiver ' +
      'for any OpenTelemetry agent are new; OpenCode and GitHub Copilot CLI are planned for v1; Cursor and Aider are planned. ' +
      'No telemetry. MIT license.',
    '',
    `Each page below is also available as Markdown. The full text of all docs is at ${abs('/llms-full.txt')}.`,
    '',
  ];
  for (const section of SECTION_ORDER) {
    const inSection = docs.filter((d) => d.data.llmsSection === section);
    if (!inSection.length) continue;
    lines.push(`## ${section}`, '');
    for (const d of inSection) {
      lines.push(`- [${d.data.title}](${abs(docMarkdownPath(d))}): ${d.data.description ?? ''} (HTML: ${abs(docPath(d))})`);
    }
    lines.push('');
  }
  lines.push(
    '## Install',
    '',
    `- [Getting started](${abs('/docs/getting-started.md')}): install with one command (curl | sh on macOS and Linux, PowerShell on Windows) or build from source; \`fleetperch update\` installs newer releases.`,
    '',
    '## Optional',
    '',
    `- [Website](${abs('/')}): landing page with screenshots of the dashboard.`,
    `- [Source code on GitHub](${REPO_URL}): Rust daemon and CLI, React dashboard, MIT license.`,
    '',
  );
  return new Response(lines.join('\n'), { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
};
