'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import { ConfirmAction } from '@/components/common/confirm-action';
import { SolutionLine } from '@/components/tickets/solution-line';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { useAnswerSolution } from '@/hooks/use-tickets';
import { errorMessageKeyWith } from '@/lib/api/errors';
import { useT } from '@/lib/i18n/i18n-provider';
import { TICKET_LIMITS } from '@/lib/tickets';
import { charCount } from '@/lib/validation';
import type { AnswerSolution, SolutionDto } from '@/types/api';

/**
 * The version the team asks the client to try, with the two answers: it works, or it is still wrong and why. The answer names the
 * version on the screen, so one that arrived meanwhile is never accepted by mistake: the server refuses the old one. Give it the
 * message id as its key, so what was typed for one version is not left for the next.
 */
export function SolutionPanel({
  ticketKey,
  solution,
  canAnswer,
}: {
  ticketKey: string;
  solution: SolutionDto;
  canAnswer: boolean;
}) {
  const t = useT();
  const answer = useAnswerSolution();
  const [explaining, setExplaining] = useState(false);
  const [body, setBody] = useState('');
  const [tooLong, setTooLong] = useState(false);
  const busy = answer.isPending;

  function send(input: AnswerSolution) {
    answer.mutate(
      { key: ticketKey, id: solution.message_id, body: input },
      {
        onSuccess: () => {
          setExplaining(false);
          setBody('');
          toast.success(t('solutions.sent'));
        },
        onError: (error) =>
          toast.error(t(errorMessageKeyWith(error, { conflict: 'solutions.stale' }))),
      },
    );
  }

  function reject() {
    const text = body.trim();
    if (text === '' || busy) {
      return;
    }
    if (charCount(text) > TICKET_LIMITS.message) {
      setTooLong(true);
      return;
    }
    setTooLong(false);
    send({ verdict: 'rejected', body: text });
  }

  return (
    <section
      aria-labelledby="solution-title"
      className="flex flex-col gap-3 rounded-lg border-2 border-primary p-4"
    >
      <h2 id="solution-title" className="text-sm font-semibold">
        {t(
          solution.verdict === null
            ? 'solutions.ready'
            : solution.verdict === 'accepted'
              ? 'solutions.acceptedTitle'
              : 'solutions.rejectedTitle',
        )}
      </h2>
      <SolutionLine solution={solution} />
      {solution.verdict === null ? (
        <p className="text-sm">{t(canAnswer ? 'solutions.question' : 'solutions.whoAnswers')}</p>
      ) : null}
      {canAnswer && !explaining ? (
        <div className="flex flex-wrap gap-2">
          <ConfirmAction
            trigger={
              <Button type="button" disabled={busy}>
                {t('solutions.works')}
              </Button>
            }
            title={t('solutions.worksTitle', { version: solution.version })}
            description={t('solutions.worksDescription')}
            confirmLabel={t('solutions.worksConfirm')}
            confirmVariant="default"
            onConfirm={() => send({ verdict: 'accepted' })}
          />
          <Button
            type="button"
            variant="outline"
            disabled={busy}
            onClick={() => setExplaining(true)}
          >
            {t('solutions.stillWrong')}
          </Button>
        </div>
      ) : null}
      {canAnswer && explaining ? (
        <form
          noValidate
          className="flex flex-col gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            reject();
          }}
        >
          <Label htmlFor="solution-reason">{t('solutions.reason')}</Label>
          <Textarea
            id="solution-reason"
            autoFocus
            className="min-h-24"
            value={body}
            disabled={busy}
            aria-invalid={tooLong ? true : undefined}
            aria-describedby="solution-reason-hint"
            onChange={(event) => setBody(event.target.value)}
          />
          <p id="solution-reason-hint" className="text-xs text-muted-foreground">
            {tooLong
              ? t('portal.textTooLong', { max: TICKET_LIMITS.message })
              : t('solutions.reasonHint')}
          </p>
          <div className="flex justify-end gap-2">
            <Button
              type="button"
              variant="ghost"
              disabled={busy}
              onClick={() => setExplaining(false)}
            >
              {t('common.cancel')}
            </Button>
            <Button type="submit" disabled={busy || body.trim() === ''}>
              {busy ? t('portal.sending') : t('solutions.reasonSend')}
            </Button>
          </div>
        </form>
      ) : null}
    </section>
  );
}
