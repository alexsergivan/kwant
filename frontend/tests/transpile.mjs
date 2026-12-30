// Turns one TypeScript module into JavaScript for the node test runner, without its imports (bundle.mjs bundles them).
// TypeScript 7 has no ts.transpileModule in its main import, so this is esbuild, as in bundle.mjs.
import { transform } from 'esbuild';

/** `source` (a .ts file's text) as an ES module, types removed. */
export async function transpile(source) {
  const { code } = await transform(source, { loader: 'ts', format: 'esm' });
  return code;
}
