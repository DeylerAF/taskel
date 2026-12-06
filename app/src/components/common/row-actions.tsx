'use client';

import { Link2, MoreHorizontal, Pencil } from 'lucide-react';
import { useState } from 'react';
import { ConfirmAction } from '@/components/common/confirm-action';
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button, buttonVariants } from '@/components/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useT } from '@/lib/i18n/i18n-provider';

/**
 * The actions of one row of a list. The caller passes only the actions the person may take on that row, so a missing
 * handler means no entry.
 */
export interface RowActions {
  onEdit?: () => void;
  onInvite?: () => void;
  onActivate?: () => void;
  /** Runs after the person confirms the question about deactivating. */
  onDeactivate?: () => void;
}

interface RowActionsMenuProps {
  actions: RowActions;
  /** The name of the row's subject: the menu button says whose actions it opens. */
  name: string;
  /** Title and text of the question asked before a deactivation (needed only when the row can deactivate). */
  deactivateTitle?: string;
  deactivateDescription?: string;
}

/**
 * The actions of a table row, in one "more" menu, so a row stays one line high (docs/milestones/M2-work-and-mcp.md,
 * Carried over from M1). Deactivating asks first, in a dialog that the menu opens when the entry is chosen.
 */
export function RowActionsMenu({
  actions,
  name,
  deactivateTitle = '',
  deactivateDescription = '',
}: RowActionsMenuProps) {
  const t = useT();
  const [confirming, setConfirming] = useState(false);
  const hasAny = Boolean(
    actions.onEdit || actions.onInvite || actions.onActivate || actions.onDeactivate,
  );

  if (!hasAny) {
    return null;
  }

  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button variant="ghost" size="icon-sm" aria-label={t('common.moreActionsFor', { name })}>
            <MoreHorizontal aria-hidden="true" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-48">
          {actions.onEdit ? (
            <DropdownMenuItem onSelect={actions.onEdit}>
              <Pencil aria-hidden="true" />
              {t('common.edit')}
            </DropdownMenuItem>
          ) : null}
          {actions.onInvite ? (
            <DropdownMenuItem onSelect={actions.onInvite}>
              <Link2 aria-hidden="true" />
              {t('users.newLink')}
            </DropdownMenuItem>
          ) : null}
          {actions.onActivate ? (
            <DropdownMenuItem onSelect={actions.onActivate}>
              {t('common.activate')}
            </DropdownMenuItem>
          ) : null}
          {actions.onDeactivate ? (
            <>
              <DropdownMenuSeparator />
              <DropdownMenuItem
                className="text-destructive focus:text-destructive"
                onSelect={() => setConfirming(true)}
              >
                {t('common.deactivate')}
              </DropdownMenuItem>
            </>
          ) : null}
        </DropdownMenuContent>
      </DropdownMenu>
      {actions.onDeactivate ? (
        <AlertDialog open={confirming} onOpenChange={setConfirming}>
          <AlertDialogContent>
            <AlertDialogHeader>
              <AlertDialogTitle>{deactivateTitle}</AlertDialogTitle>
              <AlertDialogDescription>{deactivateDescription}</AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel>{t('common.cancel')}</AlertDialogCancel>
              <AlertDialogAction
                className={buttonVariants({ variant: 'destructive' })}
                onClick={actions.onDeactivate}
              >
                {t('common.deactivate')}
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
      ) : null}
    </>
  );
}

interface RowActionButtonsProps {
  actions: RowActions;
  /** Title and text of the question asked before a deactivation. */
  deactivateTitle: string;
  deactivateDescription: string;
}

/** The actions of a page (its header), as buttons. A list row uses `RowActionsMenu` instead. */
export function RowActionButtons({
  actions,
  deactivateTitle,
  deactivateDescription,
}: RowActionButtonsProps) {
  const t = useT();

  return (
    <div className="flex flex-wrap justify-end gap-2">
      {actions.onEdit ? (
        <Button variant="outline" size="sm" onClick={actions.onEdit}>
          <Pencil aria-hidden="true" />
          {t('common.edit')}
        </Button>
      ) : null}
      {actions.onInvite ? (
        <Button variant="outline" size="sm" onClick={actions.onInvite}>
          <Link2 aria-hidden="true" />
          {t('users.newLink')}
        </Button>
      ) : null}
      {actions.onActivate ? (
        <Button variant="outline" size="sm" onClick={actions.onActivate}>
          {t('common.activate')}
        </Button>
      ) : null}
      {actions.onDeactivate ? (
        <ConfirmAction
          trigger={
            <Button variant="outline" size="sm">
              {t('common.deactivate')}
            </Button>
          }
          title={deactivateTitle}
          description={deactivateDescription}
          confirmLabel={t('common.deactivate')}
          onConfirm={actions.onDeactivate}
        />
      ) : null}
    </div>
  );
}
