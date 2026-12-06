import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { IMAGE_ROUTES } from "./images.mjs";
import { DATASET_NAMES, seedDatabase } from "./seed.mjs";
import { renderToggleSnippet } from "./toggle-snippet.mjs";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const BASELINE_SQL = path.join(REPO_ROOT, "v2/src/database/baseline.sql");
const V2_BINARY = path.join(REPO_ROOT, "v2/target/debug/janus-v2");
const RUNTIME_DIR = process.env.BREAK_UI_DIR || "/tmp/janus-break-ui";
const PROXY_PORT = Number(process.env.BREAK_UI_PORT || 3099);
const ASSET_ORIGIN = `http://127.0.0.1:${PROXY_PORT}`;

function allocatePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

async function waitForReady(port) {
  const deadline = Date.now() + 15000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`http://127.0.0.1:${port}/health/ready`);
      if (response.ok) return;
    } catch {
      // Retry until ready
    }
    await new Promise((resolve) => setTimeout(resolve, 150));
  }
  throw new Error(`janus-v2 on port ${port} did not become ready`);
}

function parseCookieDataset(cookieHeader) {
  if (!cookieHeader) return null;
  const match = /(?:^|;\s*)janus_break_ui_data=([^;]+)/.exec(cookieHeader);
  return match && DATASET_NAMES.includes(match[1]) ? match[1] : null;
}

function resolveDataset(requestUrl, cookieHeader) {
  const queryValue = requestUrl.searchParams.get("data");
  if (queryValue && DATASET_NAMES.includes(queryValue)) {
    return { dataset: queryValue, fromQuery: true };
  }
  return { dataset: parseCookieDataset(cookieHeader) || "demo", fromQuery: false };
}

function readRequestBody(request) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    request.on("data", (chunk) => chunks.push(chunk));
    request.on("end", () => resolve(Buffer.concat(chunks)));
    request.on("error", reject);
  });
}

function forwardHeaders(headers) {
  const cleaned = {};
  for (const [key, value] of Object.entries(headers)) {
    if (
      key.toLowerCase() !== "host" &&
      key.toLowerCase() !== "accept-encoding" &&
      value !== undefined
    ) {
      cleaned[key] = value;
    }
  }
  return cleaned;
}

const SKIPPED_RESPONSE_HEADERS = new Set(["content-length", "transfer-encoding", "etag"]);

function copyResponseHeaders(upstreamHeaders, dataset, setCookie) {
  const headers = {};
  for (const [key, value] of upstreamHeaders.entries()) {
    if (!SKIPPED_RESPONSE_HEADERS.has(key.toLowerCase())) {
      headers[key] = value;
    }
  }
  if (setCookie) {
    headers["set-cookie"] = `janus_break_ui_data=${dataset}; Path=/; SameSite=Lax`;
  }
  return headers;
}

function shouldInjectToggle(request, contentType, raw) {
  return (
    request.headers["hx-request"] !== "true" &&
    contentType.includes("text/html") &&
    raw.includes("</body>")
  );
}

async function proxyToBackend({ request, response, targetPort, dataset, setCookie }) {
  const url = new URL(request.url, ASSET_ORIGIN);
  url.searchParams.delete("data");
  const hasBody = request.method !== "GET" && request.method !== "HEAD";
  const body = hasBody ? await readRequestBody(request) : undefined;
  const upstream = await fetch(`http://127.0.0.1:${targetPort}${url.pathname}${url.search}`, {
    method: request.method,
    headers: forwardHeaders(request.headers),
    body,
    redirect: "manual",
  });

  const headers = copyResponseHeaders(upstream.headers, dataset, setCookie);
  const contentType = upstream.headers.get("content-type") || "";
  const raw = Buffer.from(await upstream.arrayBuffer());

  if (shouldInjectToggle(request, contentType, raw)) {
    const html = raw.toString("utf8").replace("</body>", `${renderToggleSnippet(dataset)}</body>`);
    headers["cache-control"] = "no-store";
    response.writeHead(upstream.status, headers);
    response.end(html);
    return;
  }

  response.writeHead(upstream.status, headers);
  response.end(raw);
}

async function startBackends() {
  fs.mkdirSync(RUNTIME_DIR, { recursive: true });
  const backends = new Map();
  const children = [];

  for (const datasetName of DATASET_NAMES) {
    const dbPath = path.join(RUNTIME_DIR, `${datasetName}.sqlite`);
    seedDatabase({ dbPath, baselineSqlPath: BASELINE_SQL, datasetName, assetOrigin: ASSET_ORIGIN });
    const port = await allocatePort();
    const child = spawn(V2_BINARY, [], {
      cwd: REPO_ROOT,
      env: { ...process.env, DATABASE_URL: dbPath, JANUS_V2_BIND: `127.0.0.1:${port}` },
      stdio: ["ignore", "ignore", "inherit"],
    });
    children.push(child);
    await waitForReady(port);
    backends.set(datasetName, port);
  }
  return { backends, children };
}

async function main() {
  if (!fs.existsSync(V2_BINARY)) {
    throw new Error(
      `Missing ${V2_BINARY}. Run: cargo build --manifest-path v2/Cargo.toml --locked`,
    );
  }
  const { backends, children } = await startBackends();
  const server = http.createServer(async (request, response) => {
    try {
      const requestUrl = new URL(request.url, ASSET_ORIGIN);
      const image = IMAGE_ROUTES[requestUrl.pathname];
      if (image) {
        response.writeHead(image.status, {
          "content-type": image.contentType,
          "cache-control": "no-store",
        });
        response.end(image.body);
        return;
      }
      const { dataset, fromQuery } = resolveDataset(requestUrl, request.headers.cookie);
      await proxyToBackend({
        request,
        response,
        targetPort: backends.get(dataset),
        dataset,
        setCookie: fromQuery,
      });
    } catch (error) {
      response.writeHead(502, { "content-type": "text/plain; charset=utf-8" });
      response.end(`break-ui proxy error: ${error.message}`);
    }
  });

  const shutdown = () => {
    server.close();
    for (const child of children) {
      child.kill("SIGTERM");
    }
    process.exit(0);
  };
  process.on("SIGINT", shutdown);
  process.on("SIGTERM", shutdown);

  server.listen(PROXY_PORT, "127.0.0.1", () => {
    console.log(`break-ui dev proxy ready at ${ASSET_ORIGIN}/?data=demo`);
  });
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
