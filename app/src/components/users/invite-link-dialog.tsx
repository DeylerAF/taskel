'use client';

import { Copy } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { useT } from '@/lib/i18n/i18n-provider';

interface InviteLinkDialogProps {
  /** The link to show, or null while the dialog is closed. */
  url: string | null;
  onClose: () => void;
}

/**
 * The invitation link of an account, with a copy button (docs/milestones/M1-identity.md, App). The server shows the
 * link to its creator once, so closing the dialog forgets it.
 */
export function InviteLinkDialog({ url, onClose }: InviteLinkDialogProps) {
  const t = useT();

  async function copy(value: string) {
    try {
      await navigator.clipboard.writeText(value);
      toast.success(t('common.copied'));
    } catch {
      toast.error(t('common.copyFailed'));
    }
  }

  return (
    <Dialog
      open={url !== null}
      onOpenChange={(open) => {
        if (!open) {
          onClose();
        }
      }}
    >
      <DialogContent>
        {url !== null ? (
          <>
            <DialogHeader>
              <DialogTitle>{t('users.linkTitle')}</DialogTitle>
              <DialogDescription>{t('users.linkDescription')}</DialogDescription>
            </DialogHeader>
            <div className="flex flex-col gap-3">
              <Input
                readOnly
                value={url}
                aria-label={t('users.linkTitle')}
                className="font-mono text-xs"
                onFocus={(event) => event.currentTarget.select()}
              />
              <div>
                <Button type="button" variant="outline" onClick={() => void copy(url)}>
                  <Copy aria-hidden="true" />
                  {t('users.linkCopy')}
                </Button>
              </div>
            </div>
            <DialogFooter>
              <Button type="button" onClick={onClose}>
                {t('users.linkDone')}
              </Button>
            </DialogFooter>
          </>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}
