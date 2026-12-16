import React from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { Check, Copy, ExternalLink } from "lucide-react";
import { api } from "@/lib/tauri";
import { cn } from "@/components/ui/primitives";

function CodeBlock({
  className,
  children,
}: {
  className?: string;
  children: React.ReactNode;
}) {
  const [copied, setCopied] = React.useState(false);
  const langMatch = /language-([a-zA-Z0-9_-]+)/.exec(className || "");
  const lang = langMatch?.[1] || "text";
  const rawCode = String(children).replace(/\n$/, "");

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(rawCode);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // ignore clipboard errors
    }
  };

  return (
    <div className="my-2.5 overflow-hidden rounded-md border border-border-strong bg-canvas">
      <div className="flex items-center justify-between border-b border-border bg-surface px-3 py-1.5">
        <span className="font-mono text-[10px] font-medium uppercase tracking-wider text-ink-muted">
          {lang}
        </span>
        <button
          type="button"
          onClick={() => void handleCopy()}
          className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] font-medium text-ink-secondary transition-colors hover:bg-surface-elevated hover:text-ink"
        >
          {copied ? (
            <>
              <Check className="h-3 w-3 text-status-ok" />
              <span className="text-status-ok">Copied</span>
            </>
          ) : (
            <>
              <Copy className="h-3 w-3" />
              <span>Copy</span>
            </>
          )}
        </button>
      </div>
      <pre className="overflow-x-auto p-3 font-mono text-[12px] leading-[1.55] text-ink">
        <code>{rawCode}</code>
      </pre>
    </div>
  );
}

export function AiMarkdown({
  content,
  className,
}: {
  content: string;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "ai-markdown text-[13px] leading-[1.65] text-ink break-words [&>*:first-child]:mt-0 [&>*:last-child]:mb-0",
        className
      )}
    >
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          h1: ({ children }) => (
            <h1 className="mt-4 mb-2 border-b border-border pb-1 text-[15px] font-semibold tracking-tight text-ink">
              {children}
            </h1>
          ),
          h2: ({ children }) => (
            <h2 className="mt-4 mb-2 border-b border-border/70 pb-1 text-[14px] font-semibold tracking-tight text-ink">
              {children}
            </h2>
          ),
          h3: ({ children }) => (
            <h3 className="mt-3.5 mb-1.5 text-[13px] font-semibold text-ink">
              {children}
            </h3>
          ),
          h4: ({ children }) => (
            <h4 className="mt-3 mb-1 text-[12.5px] font-semibold text-ink-secondary">
              {children}
            </h4>
          ),
          p: ({ children }) => (
            <p className="my-2 text-[13px] leading-[1.65] text-ink">{children}</p>
          ),
          ul: ({ children }) => (
            <ul className="my-2 list-disc space-y-1.5 pl-5 marker:text-brand-text">
              {children}
            </ul>
          ),
          ol: ({ children }) => (
            <ol className="my-2 list-decimal space-y-1.5 pl-5 marker:font-mono marker:text-[11px] marker:text-brand-text">
              {children}
            </ol>
          ),
          li: ({ children }) => (
            <li className="leading-[1.6] text-ink [&>p]:my-1">{children}</li>
          ),
          strong: ({ children }) => (
            <strong className="font-semibold text-ink">{children}</strong>
          ),
          em: ({ children }) => (
            <em className="italic text-ink-secondary">{children}</em>
          ),
          blockquote: ({ children }) => (
            <blockquote className="my-2.5 rounded-r-md border-l-2 border-brand bg-brand-subtle/40 px-3 py-2 text-[12.5px] leading-relaxed text-ink-secondary [&>p]:my-0.5">
              {children}
            </blockquote>
          ),
          hr: () => <hr className="my-3 border-border" />,
          table: ({ children }) => (
            <div className="my-2.5 overflow-x-auto rounded-md border border-border bg-canvas">
              <table className="w-full border-collapse text-left text-[12px]">
                {children}
              </table>
            </div>
          ),
          thead: ({ children }) => (
            <thead className="border-b border-border bg-surface-elevated text-[11px] font-semibold uppercase tracking-wide text-ink-secondary">
              {children}
            </thead>
          ),
          tbody: ({ children }) => (
            <tbody className="divide-y divide-border/70">{children}</tbody>
          ),
          tr: ({ children }) => (
            <tr className="transition-colors hover:bg-surface/70">{children}</tr>
          ),
          th: ({ children }) => (
            <th className="whitespace-nowrap px-3 py-2 font-semibold text-ink">
              {children}
            </th>
          ),
          td: ({ children }) => (
            <td className="px-3 py-2 align-top text-ink-secondary">{children}</td>
          ),
          code: ({ className: codeClass, children }) => {
            const isBlock = Boolean(codeClass) || String(children).includes("\n");
            if (isBlock) {
              return <CodeBlock className={codeClass}>{children}</CodeBlock>;
            }
            return (
              <code className="rounded border border-border bg-canvas px-1.5 py-0.5 font-mono text-[11.5px] text-brand-text">
                {children}
              </code>
            );
          },
          pre: ({ children }) => <>{children}</>,
          a: ({ href, children }) => {
            const url = (href || "").trim();
            const isSafe =
              url.startsWith("https://") ||
              url.startsWith("http://localhost") ||
              url.startsWith("http://127.0.0.1");
            if (!isSafe) {
              return <span className="font-mono text-ink-secondary">{children}</span>;
            }
            return (
              <button
                type="button"
                onClick={() => void api.openExternalUrl(url).catch(() => {})}
                className="inline-flex items-center gap-0.5 font-medium text-brand-text underline decoration-brand-text/40 underline-offset-2 hover:decoration-brand-text"
                title={url}
              >
                <span>{children}</span>
                <ExternalLink className="h-3 w-3 shrink-0" />
              </button>
            );
          },
        }}
      >
        {content}
      </ReactMarkdown>
    </div>
  );
}
