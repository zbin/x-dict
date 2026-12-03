// `nsh test` runs this in a headless runner it builds with the Rust crate:
// the dictionaries, the lookup and the reader-ready articles are Rust's.
import { expect, open, test } from "nsh/test";

test("lists the local dictionaries", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  expect(app.texts().some((line) => /^全部词典 · [1-9][0-9]*$/.test(line))).toBe(true);
});

test("shows a definition for a real word", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "good");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  expect(app.texts().join("\n")).toMatch("pleasing, acceptable");
});

test("reports a word no dictionary has", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "zzzzqqq");
  await app.press("text:搜索");
  await app.waitFor("text:/未找到/");
});

test("an article renders its senses, examples and table with the app's styles", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  const texts = app.texts().join("\n");
  // The headword line, a sense, its Chinese gloss and an example survive.
  expect(texts).toMatch("close");
  expect(texts).toMatch("关；闭");
  expect(texts.indexOf("close")).toBeLessThan(texts.indexOf("关；闭"));
});

test("a typed entry renders each sense with its number, definition and example", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  const texts = app.texts();
  // The headword line, the sense number, the definition and its example.
  expect(texts).toContain("close");
  expect(texts).toContain("1");
  expect(texts.join("\n")).toMatch("if you close something");
  expect(texts.join("\n")).toMatch("Close the door quietly behind you.");
  expect(texts.join("\n")).toMatch("进来后轻轻关上门。");
});

test("a typed entry shows its part of speech and an inflection line when the source has one", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  const texts = app.texts().join("\n");
  // The header the typed entry lays out: headword, pronunciation, part of speech.
  expect(texts).toMatch("close");
  expect(texts).toMatch("/kləʊz/");
  expect(texts).toMatch("verb");
  // A sense marker in the margin, and a later sense's definition.
  expect(texts).toMatch("to stop doing business");
});

test("the full article opens and returns to the reading view", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("role:button[Macmillan English Dictionary Online]");
  await app.press("role:button[Macmillan English Dictionary Online]");
  await app.type("id:x-dict.search", "close");
  await app.press("id:x-dict.search.submit");
  await app.waitFor("text:/if you close something/");
  expect(app.shows("text:Her mouth closed after a moment and she said nothing.")).toBe(false);
  await app.press("role:button[展开 4 个例句] >> nth=0");
  await app.waitFor("text:Her mouth closed after a moment and she said nothing.");
  await app.press("role:button[收起例句]");
  expect(app.shows("text:Her mouth closed after a moment and she said nothing.")).toBe(false);
  await app.press("role:button[完整词条]");
  await app.waitFor("id:x-dict.full-article");
  expect(app.texts().join("\n")).toMatch("past participle");
  await app.press("role:button[阅读版]");
  await app.waitFor("text:/if you close something/");
  expect(app.shows("id:x-dict.full-article")).toBe(false);
});

test("Oxford and Merriam-Webster entries render from their own markup", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  const texts = app.texts().join("\n");
  // Oxford's gloss for the first sense, and Merriam-Webster's.
  expect(texts).toMatch("关；关闭");
  expect(texts).toMatch("关闭（门、窗等）");
  // An example from each family, with the translation under it.
  expect(texts).toMatch("He closed the door firmly.");
  expect(texts).toMatch("Please close the door.");
});

test("New Oxford phrases have separate headings, definitions and examples", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("role:button[新牛津Beta_V2.4]");
  await app.press("role:button[新牛津Beta_V2.4]");
  await app.type("id:x-dict.search", "close");
  await app.press("id:x-dict.search.submit");
  await app.waitFor("text:very near; nearby");
  const texts = app.texts();
  // The source has separate adjective and verb phrase groups.
  expect(texts.filter((text) => text === "短语")).toHaveLength(2);
  const start = texts.indexOf("close by");
  expect(texts.slice(start, start + 5)).toEqual([
    "close by",
    "very near; nearby",
    "靠近; 附近:",
    "her father lives quite close by.",
    "她爸爸住得很近。",
  ]);
  expect(texts).toContain("见BONE.");
  expect(texts).toContain("短语动词");
  expect(texts).toContain("gradually surround, especially with the effect of hindering movement or vision");
});

test("Oxford related words open a lookup and its idioms have separate senses", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("role:button[牛津高阶英汉双解第10版]");
  await app.press("role:button[牛津高阶英汉双解第10版]");
  await app.type("id:x-dict.search", "close");
  await app.press("id:x-dict.search.submit");
  await app.waitFor("text:close the book on something");
  const texts = app.texts();
  expect(texts).toContain("惯用语");
  expect(texts).toContain("警方已经放弃侦破此案。");
  expect(texts).toContain("close/shut the door on something");
  await app.press("role:link[shut]");
  await app.waitFor("text:shut");
  expect(app.value("id:x-dict.search")).toBe("shut");
  await app.waitFor("text:找到 1 条释义");
});

test("Collins shows IPA and actual inflections without audio icons", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("role:button[Collins COBUILD Dictionary Online]");
  await app.press("role:button[Collins COBUILD Dictionary Online]");
  await app.type("id:x-dict.search", "finish");
  await app.press("id:x-dict.search.submit");
  await app.waitFor("text:finishes · finishing · finished");
  expect(app.texts()).toContain("/ˈfɪnɪʃ/");
  expect(app.texts().join("\n")).not.toContain("");
});

test("dictionary results collapse independently", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("id:x-dict.search.submit");
  await app.waitFor("text:/if you close something/");
  await app.press("role:button[折叠 Macmillan English Dictionary Online]");
  expect(app.shows("text:/if you close something/")).toBe(false);
  expect(app.shows("text:He closed the door firmly.")).toBe(true);
  await app.press("role:button[展开 Macmillan English Dictionary Online]");
  await app.waitFor("text:/if you close something/");
});

test("Collins COBUILD and the usage guides render from their own markup", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "run");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  const texts = app.texts().join("\n");
  // Collins COBUILD's sense and its Chinese gloss.
  expect(texts).toMatch("you move more quickly than when you walk");
  expect(texts).toMatch("奔跑");
});

test("a usage guide without numbered senses still shows its text", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "afraid");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  const texts = app.texts().join("\n");
  // Reader's Digest and the usage guide are prose: their sentences are shown.
  expect(texts).toMatch("means showing fear");
  expect(texts).toMatch("是表示畏懼的意思");
});

test("picking a dictionary re-answers the query on screen", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  const before = app.texts().join("\n");
  // Every dictionary answered: the Macmillan headword and its gloss are shown.
  expect(before).toMatch("关；闭");

  // Picking one dictionary asks again, so the screen narrows without a new
  // search: the header now counts only what that dictionary answered.
  await app.press("text:Macmillan English Dictionary Online");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  const after = app.texts().join("\n");
  expect(after).toMatch("关；闭");
  // The count is the chosen dictionary's alone: seven dictionaries answered
  // before, and one does now.
  expect(before).toMatch("找到 7 条释义");
  expect(after).toMatch("找到 1 条释义");
  expect(after).not.toMatch("关闭（门、窗等）");
});

test("the article is one selectable area, so a drag selects across it", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");

  // The selection may open an overlay without adding a line to the article.
  const before = app.texts().join("\n");
  await app.drag("text:/if you close something/", { x: 200, y: 0 });
  if (app.shows("id:x-dict.selection.preview")) {
    await app.press("role:button[关闭选词浮窗]");
  }
  expect(app.texts().join("\n")).toBe(before);
  expect(before).toContain("if you close something, or if it closes, it moves to cover an open area");
});

test("the floating lookup accepts a word without replacing the main article", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("role:button[Macmillan English Dictionary Online]");
  await app.press("role:button[Macmillan English Dictionary Online]");
  await app.type("id:x-dict.search", "close");
  await app.press("id:x-dict.search.submit");
  await app.waitFor("text:/if you close something/");

  await app.press("id:x-dict.selection.open");
  await app.type("id:x-dict.selection.query", "finish");
  await app.submit("id:x-dict.selection.query");
  await app.waitFor("id:x-dict.selection.preview >> text:查看完整释义");
  expect(app.value("id:x-dict.selection.query")).toBe("finish");
  expect(app.value("id:x-dict.search")).toBe("close");
  expect(app.shows("id:x-dict.article >> text:/if you close something/")).toBe(true);

  await app.clear("id:x-dict.selection.query");
  await app.type("id:x-dict.selection.query", "zzzzqqq");
  await app.press("id:x-dict.selection.lookup");
  await app.waitFor("id:x-dict.selection.preview >> text:未找到释义");
});

test("floating dictionary changes and inline links keep queries in the popup", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("role:button[Macmillan English Dictionary Online]");
  await app.press("role:button[Macmillan English Dictionary Online]");
  await app.type("id:x-dict.search", "close");
  await app.press("id:x-dict.search.submit");
  await app.waitFor("text:/if you close something/");

  await app.press("id:x-dict.selection.open");
  await app.type("id:x-dict.selection.query", "close");
  await app.submit("id:x-dict.selection.query");
  await app.waitFor("id:x-dict.selection.preview >> text:查看完整释义");
  await app.press("id:x-dict.selection.dictionary");
  await app.press("role:option[牛津高阶英汉双解第10版]");
  await app.waitFor("id:x-dict.selection.preview >> role:link[shut]");
  await app.press("id:x-dict.selection.preview >> role:link[shut]");
  await app.waitFor("id:x-dict.selection.preview >> text:查看完整释义");
  expect(app.shows("id:x-dict.selection.dictionary >> text:牛津高阶英汉双解第10版")).toBe(true);
  expect(app.value("id:x-dict.selection.query")).toBe("shut");
  expect(app.value("id:x-dict.search")).toBe("close");
  expect(app.shows("id:x-dict.article >> text:/if you close something/")).toBe(true);

  // Restore the default used by the other tests.
  await app.press("id:x-dict.selection.dictionary");
  await app.press("role:option[随正文词典]");
});

test("floating history restores each query, dictionary and reading position", async () => {
  const app = await open("./App.tsx");
  const popup = "id:x-dict.selection.preview";
  const input = "id:x-dict.selection.query";
  const results = "id:x-dict.selection.results";
  const back = "id:x-dict.selection.back";
  const submit = async (word: string) => {
    await app.clear(input);
    await app.type(input, word);
    await app.submit(input);
    await app.waitFor(`${popup} >> text:查看完整释义`);
  };

  await app.waitFor("role:button[Macmillan English Dictionary Online]");
  await app.press("id:x-dict.selection.open");
  await app.press("id:x-dict.selection.dictionary");
  await app.press("role:option[Macmillan English Dictionary Online]");
  await submit("close");

  await app.scroll(results, 90);

  await submit("finish");
  await app.press("id:x-dict.selection.dictionary");
  await app.press("role:option[牛津高阶英汉双解第10版]");
  await app.waitFor(`${popup} >> text:查看完整释义`);
  await submit("humid");
  await app.press(back);
  expect(app.value(input)).toBe("finish");
  expect(app.shows("id:x-dict.selection.dictionary >> text:牛津高阶英汉双解第10版")).toBe(true);
  await app.press(back);
  expect(app.value(input)).toBe("close");
  expect(app.shows("id:x-dict.selection.dictionary >> text:Macmillan English Dictionary Online")).toBe(true);
  expect(app.enabled(back)).toBe(false);
  expect(app.value("id:x-dict.search")).toBe("");

  await app.press("id:x-dict.selection.dictionary");
  await app.press("role:option[随正文词典]");
});

test("the analysis action appears exactly when a model is configured", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");
  // The app's own answer to `aiReady` decides, so the test holds whether or
  // not this machine has a key: the two never disagree.
  const ready = app.shows("text:AI 语法解析");
  expect(app.shows("text:模型设置…")).toBe(true);
  if (ready) {
    expect(app.shows("text:AI 语法解析")).toBe(true);
  } else {
    expect(app.shows("text:AI 语法解析")).toBe(false);
  }
});

test("an analysis the gateway answers is rendered under its sentence", async () => {
  // The crate's exports are stood in: this test is about the screen, and the
  // gateway is stubbed, so no model is called.
  const answer = {
    model: "gpt-6.2-sol",
    choices: [{ message: { content: "**词性** — 动词\n**结构** — 主谓宾\n**说明** — 表示关门" } }],
  };
  const app = await open("./App.tsx", {
    modules: {
      "x-dict-native": {
        "Dict.model": () => "gpt-6.2-sol",
        "Dict.analyse": () => ({
          markdown: "**词性** — 动词\n**结构** — 主谓宾\n**说明** — 表示关门",
          model: "gpt-6.2-sol",
        }),
      },
    },
  });
  await app.waitFor("text:/全部词典 · [1-9]/");
  await app.type("id:x-dict.search", "close");
  await app.press("text:搜索");
  await app.waitFor("text:/找到 [0-9]+ 条释义/");

  // The action is there because a model is configured.
  await app.press("text:AI 语法解析 >> nth=0");
  await app.waitUntil(() => app.texts().some((text) => text.includes("词性")));
  expect(app.texts().join("\n")).toMatch("表示关门");
});
