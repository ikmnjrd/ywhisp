import { createServer } from "node:http";
import { createReadStream } from "node:fs";
import { realpath, stat } from "node:fs/promises";
import { dirname, extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(dirname(fileURLToPath(import.meta.url))), "dist");
const rootRealPath = await realpath(root);
const port = Number.parseInt(process.env.PORT ?? "4173", 10);
const host = process.env.HOST ?? "127.0.0.1";

const contentTypes = new Map([
  [".html", "text/html; charset=utf-8"],
  [".js", "text/javascript; charset=utf-8"],
  [".css", "text/css; charset=utf-8"],
  [".svg", "image/svg+xml"],
  [".webmanifest", "application/manifest+json"],
]);

createServer(async (request, response) => {
  const url = new URL(request.url ?? "/", `http://${request.headers.host ?? "localhost"}`);
  let requestedPath;

  try {
    requestedPath = url.pathname === "/" ? "/index.html" : decodeURIComponent(url.pathname);
  } catch {
    response.writeHead(400);
    response.end("Bad request");
    return;
  }

  const filePath = resolve(root, `.${requestedPath}`);
  const relativePath = relative(root, filePath);

  if (relativePath.startsWith("..") || relativePath === "" || relativePath.includes(":")) {
    response.writeHead(403);
    response.end("Forbidden");
    return;
  }

  try {
    const actualPath = await realpath(filePath);
    const actualRelativePath = relative(rootRealPath, actualPath);

    if (actualRelativePath.startsWith("..") || actualRelativePath.includes(":")) {
      response.writeHead(403);
      response.end("Forbidden");
      return;
    }

    const file = await stat(actualPath);
    if (!file.isFile()) {
      throw new Error("not a file");
    }
    response.writeHead(200, {
      "content-type": contentTypes.get(extname(filePath)) ?? "application/octet-stream",
    });
    createReadStream(actualPath).pipe(response);
  } catch {
    response.writeHead(404);
    response.end("Not found");
  }
}).listen(port, host, () => {
  console.log(`ywhisp PWA preview: http://${host}:${port}`);
});
