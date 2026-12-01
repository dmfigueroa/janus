import { execFileSync } from "node:child_process";

const base = process.argv[2] ?? "origin/main";
const mergeBase = execFileSync("git", ["merge-base", "--", base, "HEAD"], {
  encoding: "utf8",
}).trim();
const diff = execFileSync(
  "git",
  [
    "diff",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--find-renames",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--unified=0",
    "--inter-hunk-context=0",
    mergeBase,
    "--",
    ":(glob)v2/src/**/*.rs",
    ":(glob)v2/tests/**/*.rs",
    ":(glob)v2/static/*.css",
  ],
  { encoding: "utf8" },
);
const exception =
  /comment-approved\((\d{4}-\d{2}-\d{2}), https:\/\/github\.com\/dmfigueroa\/janus\/pull\/\d+#discussion_r\d+\):\s+\S/;
const today = new Date().toISOString().slice(0, 10);

let file;
let lineNumber = 0;
for (const line of diff.split("\n")) {
  if (line.startsWith("diff --git ")) {
    file = undefined;
    continue;
  }
  if (!file && line.startsWith("+++ b/")) {
    file = line.slice(6);
    continue;
  }
  const hunk = /^@@ -\d+(?:,\d+)? \+(\d+)/.exec(line);
  if (hunk) {
    lineNumber = Number(hunk[1]);
    continue;
  }
  if (!file || !line.startsWith("+")) continue;

  const comment = file.endsWith(".rs") ? /^\+\s*(?:\/\/|\/\*)/ : /^\+\s*\/\*/;
  if (comment.test(line)) {
    const approval = exception.exec(line);
    const expiry = approval?.[1];
    const expiryDate = new Date(expiry);
    const validExpiry =
      expiry >= today &&
      Number.isFinite(expiryDate.getTime()) &&
      expiryDate.toISOString().slice(0, 10) === expiry;
    if (!validExpiry) {
      console.error(
        `${file}:${lineNumber}: Remove the new comment. Express behavior in names, code, or tests. For an external constraint, record human approval on this line as comment-approved(YYYY-MM-DD, review link): reason.`,
      );
      process.exitCode = 1;
    }
  }
  lineNumber += 1;
}
