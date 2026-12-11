/**
 * Single source of truth for the product name and the strings derived from it on the site.
 * The site URL is NOT here: it lives only in `astro.config.ts` (`site`), and pages read it
 * through `Astro.site` / `import.meta.env.SITE`.
 */
export const NAME = 'FleetPerch';
export const BIN = 'fleetperch';
/** Other spellings people search for; declared as alternateName so search engines connect them. */
export const ALT_NAMES = ['Fleet Perch', 'Realtime Agent Monitor', 'realtime-agent-monitor'];
export const REPO_URL = 'https://github.com/MohammadNaimDahee/realtime-agent-monitor';
export const LICENSE = 'MIT';
export const DEFAULT_PORT = 7420;

/** Canonical one-line description. Use it word for word (README, site, GitHub About, registries). */
export const CANONICAL_DESCRIPTION = `${NAME}: open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot.`;

/** The same sentence without the leading name, for places where the name is already shown. */
export const TAGLINE =
  'Open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot.';

/** Meta description for the landing page (<= 155 characters). */
export const HOME_DESCRIPTION =
  'FleetPerch is an open-source, local-first realtime agent monitor for AI coding agents: see what Claude Code and Codex do and what needs you. No telemetry.';

export const OG_IMAGE = '/og.png';
export const OG_IMAGE_ALT = `${NAME} dashboard: live AI coding agent sessions, activity chart and an attention inbox`;
