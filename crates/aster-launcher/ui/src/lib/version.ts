/**
 * Shown when the backend does not report an application version (empty or
 * missing `StateDto.version`) — e.g. development builds without a release tag.
 */
export const DEV_CHANNEL_VERSION = 'dev-channel';

/**
 * Formats the header version badge from `StateDto.version`.
 *
 * The static application version lives in the Rust `APP_VERSION` constant
 * (`crates/aster-launcher/src/state.rs`, bumped manually for release builds).
 * Non-empty versions are displayed as `v<version>`; an empty or whitespace-only
 * value falls back to `dev-channel` (no `v` prefix).
 */
export function formatAppVersion(version: string | null | undefined): string {
  const trimmed = typeof version === 'string' ? version.trim() : '';
  if (trimmed.length === 0) return DEV_CHANNEL_VERSION;
  return /^[vV]/.test(trimmed) ? `v${trimmed.slice(1)}` : `v${trimmed}`;
}
