import { describe, expect, test } from "bun:test";
import { checkExample, checkMarkdown, commandPage, type Reference } from "./docs";

const ref: Reference = {
  help: "Usage:\n  orbit status\n  orbit ls\n  orbit do <command> [args]\n  orbit commands\n  orbit --skill\n  orbit --version\n",
  commands: [{ name: "pane.split", about: "Split a pane.", args: [{ name: "direction", required: true }] }],
};

describe("CLI examples", () => {
  test("validates commands and named arguments without executing examples", () => {
    for (const source of ["orbit", "orbit ls", "orbit --help", "orbit --skill", "orbit do pane.split --direction right", `orbit do pane.split '{"direction":"right"}'`]) {
      expect(checkExample(source, ref)).toEqual([]);
    }
    expect(checkExample("orbit wat", ref)).toEqual(["unknown command or flag: wat"]);
    expect(checkExample("ORBIT_HOME=/tmp/check ./target/debug/orbit wat", ref)).toEqual(["unknown command or flag: wat"]);
    expect(checkExample("target/debug/orbit.exe wat", ref)).toEqual(["unknown command or flag: wat"]);
    expect(checkExample("orbit ls && orbit wat", ref)).toEqual(["unknown command or flag: wat"]);
    expect(checkExample("orbit --wat", ref)).toHaveLength(1);
    expect(checkExample("orbit ls --wat", ref)).toHaveLength(1);
    expect(checkExample("orbit do pane.wat", ref)).toHaveLength(1);
    expect(checkExample("orbit do pane.split --wat right", ref)).toHaveLength(1);
    expect(checkExample("orbit do pane.split --direction=right", ref)).toContain("unknown flag for do: --direction=right");
    expect(checkExample("orbit do pane.split --direction='right'", ref)).toContain("unknown flag for do: --direction=right");
    expect(checkExample('orbit ls "--wat"', ref)).toEqual(["unknown flag for ls: --wat"]);
    expect(checkExample('orbit do pane.split "--wat" right', ref)).toEqual(["unknown flag for do: --wat"]);
    expect(checkExample('orbit do pane.split "--direction" "right"', ref)).toEqual([]);
    expect(checkExample("orbit do pane.split --direction", ref)).toEqual(["missing value for --direction"]);
  });

  test("ignores flags inside quotes and comments, and other programs", () => {
    expect(checkExample(`orbit do pane.split --direction '--not-a-flag' # --comment`, ref)).toEqual([]);
    expect(checkExample("curl --not-our-flag https://example.org", ref)).toEqual([]);
    expect(checkExample("orbit ls | other --not-our-flag", ref)).toEqual([]);
    expect(checkExample("orbit do pane.split --direction orbit", ref)).toEqual([]);
  });

  test("reports inline and fenced examples with file and line", () => {
    expect(checkMarkdown("README.md", "Text `orbit wat`.\n\n```sh\norbit ls --wat\n```", ref)).toEqual([
      "README.md:1: unknown command or flag: wat",
      "README.md:4: unknown flag for ls: --wat",
    ]);
    expect(checkMarkdown("docs/example.md", "~~~sh\norbit do pane.split \\\n  --wat right\n~~~", ref)).toEqual(["docs/example.md:2: unknown flag for do: --wat"]);
    expect(checkMarkdown("README.md", "Plain prose orbit wat is not code.", ref)).toEqual([]);
  });
});

test("command reference comes from the catalog", () => {
  const page = commandPage(ref.commands);
  expect(page).toContain("`orbit commands`");
  expect(page).toContain("## `pane.split`");
  expect(page).toContain("| `direction` | yes |");
  expect(page).toContain("Split a pane.");
  expect(checkMarkdown("docs/commands.md", page, ref)).toEqual([]);
});

