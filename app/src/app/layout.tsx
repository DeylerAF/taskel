import type { Metadata } from 'next';
import type { ReactNode } from 'react';
import { Providers } from '@/components/providers';
import { APP_TITLE } from '@/lib/tickets';
import './globals.css';

export const metadata: Metadata = {
  title: APP_TITLE,
};

// The providers hold the client state (locale, theme, session and query cache). Each group of pages sets up its own
// frame: the sign-in and invitation pages, or the shell of a signed-in person.
export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="es" suppressHydrationWarning>
      <body className="min-h-screen bg-background font-sans text-foreground antialiased">
        <Providers>{children}</Providers>
      </body>
    </html>
  );
}
