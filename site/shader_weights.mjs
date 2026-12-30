// The browser sees the final WGSL after the SDK, scene and feature selections.
// Only the optional weight run retains it. Keep timing visits free of this work.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';

export const FIRST_PICTURE_LIMIT = 40_000;

export function entries(output) {
  const values = new Map();
  for (const [, name, count] of output.matchAll(/^(\S+): (\d+) operations$/gm)) {
    if (values.has(name)) throw Error('Duplicate WGSL entry ' + name);
    values.set(name, Number(count));
  }
  if (!values.size) throw Error('weigh_shader returned no entry points');
  return values;
}

// Include a pipeline requested during loading even when compilation only
// completed after the first picture. A late *request* belongs to a later tier.
export async function firstPicture(pipelines, playing, weigh) {
  const modules = new Map();
  const counted = new Map();
  for (const pipeline of pipelines) {
    if (!Number.isFinite(pipeline.asked)) throw Error('Missing pipeline request time');
    if (pipeline.asked > playing) continue;
    if (!pipeline.programs?.length) throw Error('Missing first-picture shader');
    for (const [module, requested] of pipeline.programs) {
      if (!Number.isSafeInteger(module) || module < 0) throw Error('Uncaptured shader module');
      if (!modules.has(module)) modules.set(module, await weigh(module));
      const weights = modules.get(module);
      const entry = requested ?? (weights.size === 1 ? weights.keys().next().value : null);
      if (!weights.has(entry)) throw Error('Missing or ambiguous entry point in module ' + module + ' (' + entry + ')');
      const operations = weights.get(entry);
      counted.set(module + '/' + entry, { module, entry, operations, label: pipeline.label });
    }
  }
  if (!counted.size) throw Error('No first-picture pipelines were observed');
  return [...counted.values()].sort((a, b) => b.operations - a.operations);
}

export async function weighPage(tool, tab, pipelines, playing) {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), 'thrum-wgsl-'));
  const file = path.join(dir, 'module.wgsl');
  try {
    return await firstPicture(pipelines, playing, async module => {
      const code = await tab.evaluate('top.__wgsl[' + module + ']');
      if (typeof code !== 'string' || !code.length) throw Error('No WGSL for module ' + module);
      await fs.writeFile(file, code);
      return entries(execFileSync(tool, [file], { encoding: 'utf8' }));
    });
  } finally {
    await fs.rm(dir, { recursive: true, force: true });
  }
}
