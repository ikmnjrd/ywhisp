import { cp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const dist = join(root, "dist");

await rm(dist, { force: true, recursive: true });
await mkdir(dist, { recursive: true });
const buildId = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
await cp(join(root, "index.html"), join(dist, "index.html"));
const mainScript = await readFile(join(root, "build", "main.js"), "utf8");
await writeFile(join(dist, "main.js"), mainScript.replaceAll("__BUILD_ID__", buildId));
const serviceWorker = await readFile(join(root, "build", "service-worker.js"), "utf8");
await writeFile(
  join(dist, "service-worker.js"),
  serviceWorker.replaceAll("__BUILD_ID__", buildId),
);
await cp(join(root, "src", "styles.css"), join(dist, "styles.css"));
await cp(join(root, "public"), dist, { recursive: true });
