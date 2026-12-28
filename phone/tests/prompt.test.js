import { expect, test } from "bun:test";
import { completionWord, fileRef, images } from "../src/chat/prompt.js";
import syntax from "../../crates/prompt/tests/syntax.json";

test("phone references and completion boundaries match pi prompts", () => {
  expect(images).toEqual(syntax.images);
  for (const [path, ref] of syntax.files) expect(fileRef(path)).toBe(ref);
  for (const [text, word] of syntax.words) expect(completionWord(text) ?? null).toBe(word);
});
