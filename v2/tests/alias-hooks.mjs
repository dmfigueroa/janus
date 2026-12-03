import { fileURLToPath, pathToFileURL } from "node:url";
import path from "node:path";
import fs from "node:fs";

const root = fileURLToPath(new URL("../../", import.meta.url));
const extensions = [".ts", ".tsx", ".js", ".mjs"];

export async function resolve(specifier, context, nextResolve) {
  const redirected = redirect(specifier, context.parentURL);
  if (redirected) return nextResolve(redirected, context);
  return nextResolve(specifier, context);
}

function redirect(specifier, parentURL) {
  if (specifier.startsWith("@/")) {
    return fileWithExtension(path.join(root, "src", specifier.slice(2)));
  }
  if (specifier.startsWith("@test/")) {
    return fileWithExtension(path.join(root, "test", specifier.slice(6)));
  }
  if (!parentURL || !(specifier.startsWith("./") || specifier.startsWith("../"))) return undefined;
  return fileWithExtension(path.resolve(path.dirname(fileURLToPath(parentURL)), specifier));
}

function fileWithExtension(basePath) {
  if (fs.existsSync(basePath) && fs.statSync(basePath).isFile()) {
    return pathToFileURL(basePath).href;
  }
  const match = extensions
    .map((extension) => `${basePath}${extension}`)
    .find((candidate) => fs.existsSync(candidate));
  return pathToFileURL(match ?? basePath).href;
}
