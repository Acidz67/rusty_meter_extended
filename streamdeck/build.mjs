import { build } from "esbuild";
import { writeFile } from "node:fs/promises";

const bin = "com.rustymeter.modes.sdPlugin/bin";

await build({
	entryPoints: ["src/plugin.ts"],
	outfile: `${bin}/plugin.js`,
	bundle: true,
	platform: "node",
	format: "esm",
	target: "node24",
	// "ws" is CommonJS and calls require() for Node's built-in modules.
	banner: { js: 'import { createRequire } from "node:module"; const require = createRequire(import.meta.url);' },
});
await writeFile(`${bin}/package.json`, '{ "type": "module" }\n');
