#!/usr/bin/env node
// Verifies translation completeness and literal `$t('key')` usages.
// Runs as part of `npm run check` (and thus CI).

import { readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const i18nDir = join(root, 'src/lib/i18n');

function flatten(value, prefix, out) {
  if (typeof value === 'string') {
    out.set(prefix, value);
    return;
  }
  if (value && typeof value === 'object') {
    for (const [key, child] of Object.entries(value)) {
      flatten(child, prefix ? `${prefix}.${key}` : key, out);
    }
    return;
  }
  out.set(prefix, value);
}

function loadLocale(name) {
  const parsed = JSON.parse(readFileSync(join(i18nDir, `${name}.json`), 'utf8'));
  const flat = new Map();
  flatten(parsed, '', flat);
  return flat;
}

function walk(dir, files = []) {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) {
      if (entry === 'node_modules' || entry === 'dist') continue;
      walk(full, files);
    } else if (full.endsWith('.svelte') || full.endsWith('.ts')) {
      files.push(full);
    }
  }
  return files;
}

const en = loadLocale('en');
const vi = loadLocale('vi');

const errors = [];

for (const [key, value] of en) {
  if (typeof value !== 'string' || value.trim() === '') {
    errors.push(`en.${key}: empty or non-string value`);
  }
  if (!vi.has(key)) {
    errors.push(`vi is missing key: ${key}`);
  }
}
for (const [key, value] of vi) {
  if (typeof value !== 'string' || value.trim() === '') {
    errors.push(`vi.${key}: empty or non-string value`);
  }
  if (!en.has(key)) {
    errors.push(`en is missing key: ${key}`);
  }
}

// Keys constructed dynamically in components must exist in both locales.
for (const key of [
  'themes.0',
  'themes.1',
  'themes.2',
  'themes.3',
  'display.modes.on.name',
  'display.modes.on.description',
  'display.modes.off.name',
  'display.modes.off.description',
  'display.modes.follow.name',
  'display.modes.follow.description',
  'about.roles.zehnm',
  'about.roles.shine911',
  'about.roles.modhack',
]) {
  if (!en.has(key)) errors.push(`en is missing dynamic key: ${key}`);
  if (!vi.has(key)) errors.push(`vi is missing dynamic key: ${key}`);
}

// Check literal $t('...') / translate('...') usages in source.
for (const file of walk(join(root, 'src'))) {
  const source = readFileSync(file, 'utf8');
  // Find all `$t('...')`, `translate('...')`, and `translateFor(locale, '...')` calls.
  const callPattern = /(?:\$t|translateFor\([^,)]*,\s*|translate)\(\s*['"]([A-Za-z0-9_.-]+)['"]/g;
  let match;
  while ((match = callPattern.exec(source)) !== null) {
    const key = match[1];
    if (!en.has(key)) {
      errors.push(`${relative(root, file)}: literal key "${key}" is missing from en.json`);
    }
    if (!vi.has(key)) {
      errors.push(`${relative(root, file)}: literal key "${key}" is missing from vi.json`);
    }
  }
}

if (errors.length > 0) {
  console.error(`i18n check failed (${errors.length} issue(s)):`);
  for (const error of errors) console.error(`  - ${error}`);
  process.exit(1);
}

console.log(
  `i18n check passed: ${en.size} keys in en.json and vi.json, key sets identical, literal usages resolved`,
);
