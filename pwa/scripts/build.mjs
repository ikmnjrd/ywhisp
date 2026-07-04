import { cp, mkdir, rm } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const dist = join(root, "dist");

await rm(dist, { force: true, recursive: true });
await mkdir(dist, { recursive: true });
await cp(join(root, "index.html"), join(dist, "index.html"));
await cp(join(root, "build", "main.js"), join(dist, "main.js"));
await cp(join(root, "build", "service-worker.js"), join(dist, "service-worker.js"));
await cp(join(root, "src", "styles.css"), join(dist, "styles.css"));
await cp(join(root, "public"), dist, { recursive: true });
