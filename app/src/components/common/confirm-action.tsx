'use client';

import type { ReactNode } from 'react';
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { buttonVariants } from '@/components/ui/button';
import { useT } from '@/lib/i18n/i18n-provider';

interface ConfirmActionProps {
  /** The control that opens the question: one button. */
  trigger: ReactNode;
  title: string;
  description: string;
  /** The label of the button that goes ahead, for example "Revoke". */
  confirmLabel: string;
  /** Red for a removal (the default). A change that is not a loss, such as closing a ticket, uses the plain button. */
  confirmVariant?: 'destructive' | 'default';
  onConfirm: () => void;
}

/** Asks before a change that cannot be undone from the page. Confirming closes the dialog and runs `onConfirm`. */
export function ConfirmAction({
  trigger,
  title,
  description,
  confirmLabel,
  confirmVariant = 'destructive',
  onConfirm,
}: ConfirmActionProps) {
  const t = useT();

  return (
    <AlertDialog>
      <AlertDialogTrigger asChild>{trigger}</AlertDialogTrigger>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{t('common.cancel')}</AlertDialogCancel>
          <AlertDialogAction
            className={buttonVariants({ variant: confirmVariant })}
            onClick={onConfirm}
          >
            {confirmLabel}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
