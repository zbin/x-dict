import type { Entry } from "./cli";

type Sense = NonNullable<Entry["presentation"]>["senses"][number];

function escapeMarkdown(value: string): string {
  return value.replace(/[\\`*_{}\[\]<>()#+.!|>-]/g, "\\$&");
}

function senseBlocks(sense: Sense): string[] {
  const marker = sense.marker && `**${escapeMarkdown(sense.marker)}**`;
  const definition = [marker, escapeMarkdown(sense.english_definition)].filter(Boolean).join(" ");
  return [
    sense.part_of_speech ? `**${escapeMarkdown(sense.part_of_speech)}**` : "",
    definition,
    escapeMarkdown(sense.chinese_definition),
    ...sense.examples.map((example) =>
      [example.english, example.chinese].filter(Boolean).map((line) => `> ${escapeMarkdown(line)}`).join("\n\n"),
    ),
    ...sense.children.flatMap(senseBlocks),
  ].filter(Boolean);
}

export function previewMarkdown(entry: Entry): string {
  const blocks = [`# ${escapeMarkdown(entry.headword)}`];
  const presentation = entry.presentation;
  if (presentation) {
    const { header, senses, secondary_sections: sections } = presentation;
    const metadata = [header.phonetic && `/${header.phonetic}/`, header.part_of_speech].filter(Boolean).join(" · ");
    if (metadata) blocks.push(escapeMarkdown(metadata));
    if (header.inflections.length) blocks.push(escapeMarkdown(header.inflections.join(" · ")));
    blocks.push(...senses.flatMap(senseBlocks));
    for (const section of sections) {
      if (section.heading) blocks.push(`## ${escapeMarkdown(section.heading)}`);
      if (section.phrases?.length) {
        for (const phrase of section.phrases) {
          blocks.push(`### ${escapeMarkdown(phrase.title)}`, ...phrase.senses.flatMap(senseBlocks));
        }
      } else {
        blocks.push(escapeMarkdown(section.content));
      }
    }
  } else {
    const body = entry.text?.trim() || "请更新 x-dict CLI 以预览此词条。";
    const lines = body.split("\n");
    if (lines[0]?.trim() === entry.headword) lines.shift();
    blocks.push(...lines.filter(Boolean).map(escapeMarkdown));
  }
  // Bound the detail shown in the launcher. Copying the entry still includes all its text.
  const preview = [];
  let size = 0;
  for (const block of blocks) {
    if (size + block.length + 2 > 14_000) {
      preview.push("… 可通过「复制词条」获取完整内容。");
      break;
    }
    preview.push(block);
    size += block.length + 2;
  }
  return preview.join("\n\n");
}
