import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const oxlintPath = join(process.cwd(), "node_modules", ".bin", "oxlint");
const rule = "prefer-parameter-destructuring/prefer-parameter-destructuring";
let fixtureDirectoryUnderRepositoryRoot: string;
let fixtureNumber = 0;

function lint(code: string) {
  fixtureNumber += 1;
  const fixturePath = join(fixtureDirectoryUnderRepositoryRoot, `Fixture${fixtureNumber}.tsx`);
  writeFileSync(fixturePath, code);

  const result = spawnSync(
    oxlintPath,
    ["--config", ".oxlintrc.json", "-A", "all", "-D", rule, fixturePath],
    { cwd: process.cwd(), encoding: "utf8" },
  );

  return {
    output: `${result.stdout}${result.stderr}`,
    status: result.status,
  };
}

beforeAll(() => {
  fixtureDirectoryUnderRepositoryRoot = mkdtempSync(
    join(process.cwd(), "tools/oxlint/prefer-parameter-destructuring-"),
  );
});

afterAll(() => {
  rmSync(fixtureDirectoryUnderRepositoryRoot, { recursive: true, force: true });
});

describe("prefer-parameter-destructuring", () => {
  it("rejects the PR #441 add-mutation input binding that the operator corrected", () => {
    const pastMistake = `
      type AddToWatchlistInput = {
        watchlistId: number;
        media: { id: string };
        insertionPosition?: string;
        referenceItemId?: number;
      };

      export async function addToWatchlistMutation(
        input: AddToWatchlistInput,
      ): Promise<void> {
        const { watchlistId, media, insertionPosition, referenceItemId } = input;
        void watchlistId;
        void media;
        void insertionPosition;
        void referenceItemId;
      }
    `;

    const result = lint(pastMistake);
    expect(result.status).not.toBe(0);
    expect(result.output).toContain("Destructure this object in the parameter list");
  });

  it("rejects props binding then immediate object destructure", () => {
    const result = lint(`
      type Props = { blocks: string[]; itemOrderMode: string };
      export function WatchlistTimelineVirtualList(props: Props) {
        const { blocks, itemOrderMode } = props;
        return blocks.length + itemOrderMode.length;
      }
    `);
    expect(result.status).not.toBe(0);
    expect(result.output).toContain("Destructure this object in the parameter list");
  });

  it("allows parameter-list destructuring", () => {
    const result = lint(`
      type AddToWatchlistInput = {
        watchlistId: number;
        media: { id: string };
      };

      export async function addToWatchlistMutation({
        watchlistId,
        media,
      }: AddToWatchlistInput): Promise<number> {
        return watchlistId + media.id.length;
      }
    `);
    expect(result).toMatchObject({ status: 0 });
  });

  it("allows keeping an object param without immediate destructure", () => {
    const result = lint(`
      type Input = { id: string };
      export function summarize(input: Input): string {
        return input.id.toUpperCase();
      }
    `);
    expect(result).toMatchObject({ status: 0 });
  });

  it("reports the matching declarator when the first statement declares multiple bindings", () => {
    const result = lint(`
      type Input = { id: string };
      export function inspect(input: Input) {
        let cached, { id } = input;
        return id + String(cached);
      }
    `);
    expect(result.status).not.toBe(0);
    expect(result.output).toContain("Destructure this object in the parameter list");
    expect(result.output).toContain("binding `input`");
  });
});
