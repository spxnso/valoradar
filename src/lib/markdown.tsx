import { createElement, Fragment, memo, useMemo, type ReactNode } from "react";

/**
 * Minimal markdown renderer for release notes. It produces React elements
 * only — never HTML strings — so remote note content cannot inject markup,
 * and it adds no dependency to the bundle. Supports the subset release-please
 * changelogs use: headings, paragraphs, bullet/ordered lists, bold, italic,
 * inline code, links and horizontal rules. Links are reported through
 * `onLink` (Rust allowlists the host) instead of navigating the webview.
 */

type OnLink = (url: string) => void;

interface InlinePattern {
  regex: RegExp;
  render: (match: RegExpMatchArray, key: number, onLink: OnLink) => ReactNode;
}

/** Order matters at equal indexes: code, then bold, then italic, then links. */
const INLINE: InlinePattern[] = [
  {
    regex: /`([^`\n]+)`/,
    render: (m, key) => createElement("code", { key }, m[1]),
  },
  {
    regex: /\*\*([^*\n]+)\*\*/,
    render: (m, key) => createElement("strong", { key }, m[1]),
  },
  {
    regex: /\*([^*\n]+)\*/,
    render: (m, key) => createElement("em", { key }, m[1]),
  },
  {
    regex: /_([^_\n]+)_/,
    render: (m, key) => createElement("em", { key }, m[1]),
  },
  {
    regex: /\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/,
    render: (m, key, onLink) =>
      createElement(
        "a",
        {
          key,
          href: m[2],
          title: m[2],
          onClick: (event: { preventDefault: () => void }) => {
            event.preventDefault();
            onLink(m[2]);
          },
        },
        m[1],
      ),
  },
];

/** Renders one line of inline markdown into React nodes. */
function renderInline(text: string, onLink: OnLink): ReactNode[] {
  const nodes: ReactNode[] = [];
  let rest = text;
  let key = 0;
  while (rest.length > 0) {
    let earliest: { index: number; length: number; pattern: InlinePattern; match: RegExpMatchArray } | null =
      null;
    for (const pattern of INLINE) {
      const match = rest.match(pattern.regex);
      if (!match || match.index === undefined) continue;
      if (earliest === null || match.index < earliest.index) {
        earliest = { index: match.index, length: match[0].length, pattern, match };
      }
    }
    if (earliest === null) {
      nodes.push(rest);
      break;
    }
    if (earliest.index > 0) nodes.push(rest.slice(0, earliest.index));
    nodes.push(earliest.pattern.render(earliest.match, key++, onLink));
    rest = rest.slice(earliest.index + earliest.length);
  }
  return nodes;
}

type Block =
  | { type: "heading"; level: number; text: string }
  | { type: "paragraph"; text: string }
  | { type: "ul"; items: string[] }
  | { type: "ol"; items: string[] }
  | { type: "hr" };

const HEADING = /^(#{1,4})\s+(.+?)\s*#*\s*$/;
const UL_ITEM = /^\s*[-*]\s+(.+)$/;
const OL_ITEM = /^\s*\d+[.)]\s+(.+)$/;
const HR = /^\s*([-*_]\s*){3,}$/;

/** Splits markdown into block-level nodes; consecutive lines join paragraphs. */
function parseBlocks(text: string): Block[] {
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  const flushParagraph = () => {
    if (paragraph.length > 0) {
      blocks.push({ type: "paragraph", text: paragraph.join(" ") });
      paragraph = [];
    }
  };
  for (const line of text.split("\n")) {
    const heading = line.match(HEADING);
    const ul = line.match(UL_ITEM);
    const ol = line.match(OL_ITEM);
    if (line.trim() === "") {
      flushParagraph();
    } else if (HR.test(line)) {
      flushParagraph();
      blocks.push({ type: "hr" });
    } else if (heading) {
      flushParagraph();
      blocks.push({ type: "heading", level: heading[1].length, text: heading[2] });
    } else if (ul) {
      flushParagraph();
      const last = blocks[blocks.length - 1];
      if (last && last.type === "ul") last.items.push(ul[1]);
      else blocks.push({ type: "ul", items: [ul[1]] });
    } else if (ol) {
      flushParagraph();
      const last = blocks[blocks.length - 1];
      if (last && last.type === "ol") last.items.push(ol[1]);
      else blocks.push({ type: "ol", items: [ol[1]] });
    } else {
      paragraph.push(line.trim());
    }
  }
  flushParagraph();
  return blocks;
}

function renderBlock(block: Block, key: number, onLink: OnLink): ReactNode {
  switch (block.type) {
    case "heading":
      return createElement(`h${Math.min(block.level, 4)}`, { key }, renderInline(block.text, onLink));
    case "paragraph":
      return createElement("p", { key }, renderInline(block.text, onLink));
    case "ul":
      return createElement(
        "ul",
        { key },
        block.items.map((item, i) => createElement("li", { key: i }, renderInline(item, onLink))),
      );
    case "ol":
      return createElement(
        "ol",
        { key },
        block.items.map((item, i) => createElement("li", { key: i }, renderInline(item, onLink))),
      );
    case "hr":
      return createElement("hr", { key });
  }
}

export const Markdown = memo(function Markdown({
  text,
  onLink,
}: {
  text: string;
  onLink: OnLink;
}) {
  const blocks = useMemo(() => parseBlocks(text), [text]);
  return createElement(
    Fragment,
    null,
    blocks.map((block, i) => renderBlock(block, i, onLink)),
  );
});
