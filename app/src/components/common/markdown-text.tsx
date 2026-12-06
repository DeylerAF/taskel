'use client';

import type { ReactNode } from 'react';
import Markdown, { type Components } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { cn } from '@/lib/utils';

// Raw HTML is not rendered: react-markdown escapes it, so a script tag in a description or a comment is shown as text
// (docs/SPEC.md section 4, "User content renders as sanitised Markdown"). Images are not loaded either: a picture on
// another server would be a request the policy does not allow, and it would tell that server who is reading.
const COMPONENTS: Components = {
  img: ({ alt }) => <span>{alt}</span>,
  a: ({ href, children }) => (
    <a
      href={href}
      target="_blank"
      rel="noopener noreferrer nofollow"
      className="font-medium text-primary underline underline-offset-4"
    >
      {children}
    </a>
  ),
  h1: ({ children }) => <p className="font-semibold">{children}</p>,
  h2: ({ children }) => <p className="font-semibold">{children}</p>,
  h3: ({ children }) => <p className="font-semibold">{children}</p>,
  h4: ({ children }) => <p className="font-semibold">{children}</p>,
  h5: ({ children }) => <p className="font-semibold">{children}</p>,
  h6: ({ children }) => <p className="font-semibold">{children}</p>,
  ul: ({ children }) => <ul className="list-disc space-y-1 pl-5">{children}</ul>,
  ol: ({ children }) => <ol className="list-decimal space-y-1 pl-5">{children}</ol>,
  pre: ({ children }) => (
    <pre className="overflow-x-auto rounded-md bg-muted p-3 font-mono text-xs">{children}</pre>
  ),
  code: ({ children }) => <code className="font-mono text-xs">{children}</code>,
  blockquote: ({ children }) => (
    <blockquote className="border-l-2 border-border pl-3 text-muted-foreground">
      {children}
    </blockquote>
  ),
};

/** True when a link's text is its own address (an autolink), so that the address is not written twice. */
function isOwnAddress(text: ReactNode, href: string): boolean {
  return typeof text === 'string' && (text === href || text === href.replace(/^mailto:/, ''));
}

/**
 * The components with links as plain text (milestone M5-0A, item 11): the link's text, and its address after it, so that a reader
 * sees where it leads and nothing in the text can be followed. The assistant's answers use it, because a link that the model writes
 * must not look like a link of the company.
 */
const PLAIN_LINK_COMPONENTS: Components = {
  ...COMPONENTS,
  a: ({ href, children }) => (
    <>
      <span>{children}</span>
      {href !== undefined && !isOwnAddress(children, href) ? (
        <span className="break-all"> ({href})</span>
      ) : null}
    </>
  ),
};

/**
 * User text (a description, a comment, a project description) shown as Markdown with raw HTML off. `links="text"` shows its links as
 * plain text instead of links (the assistant's answers).
 */
export function MarkdownText({
  text,
  className,
  links = 'open',
}: {
  text: string;
  className?: string;
  links?: 'open' | 'text';
}) {
  return (
    <div className={cn('flex min-w-0 flex-col gap-2 break-words', className)}>
      <Markdown
        remarkPlugins={[remarkGfm]}
        components={links === 'text' ? PLAIN_LINK_COMPONENTS : COMPONENTS}
      >
        {text}
      </Markdown>
    </div>
  );
}
