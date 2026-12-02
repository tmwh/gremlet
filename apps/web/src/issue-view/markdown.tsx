import { Trans } from "@lingui/react/macro";
import type { ReactNode } from "react";
import { SafeLink, safeHref } from "../safe-link";
import { type Block, type DiffBlock, type Inline, type Op, parseInline } from "./markdown-model";

function Inlines({ nodes }: { nodes: Inline[] }): ReactNode {
  return nodes.map((node, index) => {
    const key = index;
    if (node.type === "text") return node.value;
    if (node.type === "code")
      return (
        <code key={key} className="rounded bg-muted px-1 font-mono text-[0.9em]">
          {node.value}
        </code>
      );
    if (node.type === "strong")
      return (
        <strong key={key}>
          <Inlines nodes={node.children} />
        </strong>
      );
    if (node.type === "em")
      return (
        <em key={key}>
          <Inlines nodes={node.children} />
        </em>
      );
    if (node.type === "image")
      return (
        <span
          key={key}
          data-md-image
          className="my-1 inline-block rounded border border-border px-2 py-1 text-sm text-muted-foreground"
        >
          <Trans>Image: {node.name}, not shown</Trans>
        </span>
      );
    if (!/^https?:\/\//i.test(node.href) || !safeHref(node.href)) return node.raw;
    return (
      <SafeLink
        key={key}
        href={node.href}
        target="_blank"
        className="text-link underline-offset-4 hover:underline"
      >
        <Inlines nodes={node.children} />
      </SafeLink>
    );
  });
}

const Text = ({ text }: { text: string }) => <Inlines nodes={parseInline(text)} />;

function Words({ ops }: { ops: Op[] }) {
  return ops.map((step, index) =>
    step.op === "same" ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: steps have no identity of their own
      <span key={index}>{step.value}</span>
    ) : step.op === "del" ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: steps have no identity of their own
      <del key={index} data-md-removed className="text-diff-del">
        {step.value}
      </del>
    ) : (
      // biome-ignore lint/suspicious/noArrayIndexKey: steps have no identity of their own
      <ins key={index} data-md-added className="text-diff-add underline">
        {step.value}
      </ins>
    ),
  );
}

const headings = ["text-2xl", "text-xl", "text-lg", "text-base", "text-base", "text-sm"];

function BlockView({ block, ops }: { block: Block; ops?: Op[] }): ReactNode {
  const inner = (text: string) => (ops ? <Words ops={ops} /> : <Text text={text} />);
  if (block.type === "heading") {
    const Tag = `h${block.level}` as "h1";
    return (
      <Tag className={`mt-5 mb-2 font-semibold ${headings[block.level - 1]}`}>
        {inner(block.text)}
      </Tag>
    );
  }
  if (block.type === "paragraph") return <p className="my-2 leading-7">{inner(block.text)}</p>;
  if (block.type === "code")
    return (
      <pre className="my-3 overflow-x-auto rounded-md bg-muted p-3 font-mono text-xs">
        <code>{block.text}</code>
      </pre>
    );
  if (block.type === "rule") return <hr className="my-4 border-border" />;
  if (block.type === "quote")
    return (
      <blockquote className="my-3 border-s-2 border-border ps-3 text-muted-foreground">
        <Blocks blocks={block.blocks} />
      </blockquote>
    );
  if (block.type === "list") {
    const Tag = block.ordered ? "ol" : "ul";
    return (
      <Tag className={`my-2 ps-6 ${block.ordered ? "list-decimal" : "list-disc"}`}>
        {block.items.map((entry, index) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: items have no identity of their own
          <li key={index}>
            <Text text={entry.text} />
            <Blocks blocks={entry.children} />
          </li>
        ))}
      </Tag>
    );
  }
  return (
    <div data-scrolls-sideways className="my-3 overflow-x-auto">
      <table className="w-full border-collapse text-sm [overflow-wrap:normal]">
        <thead>
          <tr>
            {block.head.map((cell, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: cells have no identity of their own
              <th key={index} className="border border-border px-2 py-1 text-start font-semibold">
                <Text text={cell} />
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {block.rows.map((row, rowIndex) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: rows have no identity of their own
            <tr key={rowIndex}>
              {row.map((cell, index) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: cells have no identity of their own
                <td key={index} className="border border-border px-2 py-1">
                  <Text text={cell} />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Blocks({ blocks }: { blocks: Block[] }) {
  return blocks.map((block, index) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity of their own
    <BlockView key={index} block={block} />
  ));
}

/** A document as the page's own elements: nothing in the text becomes markup. */
export function Markdown({ blocks }: { blocks: Block[] }) {
  return (
    <div data-markdown className="text-sm wrap-anywhere">
      <Blocks blocks={blocks} />
    </div>
  );
}

/** The rendered document with what was added marked by a bar and underline, and what is gone struck through. */
export function MarkdownChanges({ blocks }: { blocks: DiffBlock[] }) {
  return (
    <div data-markdown="changes" className="text-sm wrap-anywhere">
      {blocks.map((entry, index) =>
        entry.mark === "same" ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity of their own
          <BlockView key={index} block={entry.block} />
        ) : entry.mark === "removed" ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity of their own
          <div key={index} data-md-block="removed" className="text-diff-del line-through">
            <BlockView block={entry.block} />
          </div>
        ) : entry.mark === "added" ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity of their own
          <div key={index} data-md-block="added" className="border-s-2 border-diff-add ps-3">
            <BlockView block={entry.block} />
          </div>
        ) : entry.words ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity of their own
          <div key={index} data-md-block="changed" className="border-s-2 border-diff-add ps-3">
            <BlockView block={entry.block} ops={entry.words} />
          </div>
        ) : (
          // biome-ignore lint/suspicious/noArrayIndexKey: blocks have no identity of their own
          <div key={index} data-md-block="changed" className="border-s-2 border-diff-add ps-3">
            {entry.before && (
              <div data-md-block="removed" className="text-diff-del line-through">
                <BlockView block={entry.before} />
              </div>
            )}
            <BlockView block={entry.block} />
          </div>
        ),
      )}
    </div>
  );
}
