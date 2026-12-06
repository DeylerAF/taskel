'use client';

import Link from 'next/link';
import { Button } from '@/components/ui/button';
import { useT } from '@/lib/i18n/i18n-provider';

/** The page for an address that does not exist. Its texts go through the translator, like every other page. */
export default function NotFound() {
  const t = useT();

  return (
    <div className="mx-auto flex max-w-md flex-col items-center gap-4 px-4 py-16 text-center">
      <h1 className="text-2xl font-semibold tracking-tight">{t('notFound.title')}</h1>
      <p className="text-sm text-muted-foreground">{t('notFound.description')}</p>
      <Button asChild variant="outline">
        <Link href="/">{t('notFound.home')}</Link>
      </Button>
    </div>
  );
}
