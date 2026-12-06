'use client';

import { Copy } from 'lucide-react';
import { toast } from 'sonner';
import { SERVER_NAME } from '@/components/settings/connect-claude';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Skeleton } from '@/components/ui/skeleton';
import { useMcpAddress } from '@/hooks/use-oauth';
import { useServerUrl } from '@/lib/api/server-url';
import { useT } from '@/lib/i18n/i18n-provider';
import { isPublicHttpsAddress } from '@/lib/oauth/address';

/**
 * "Connect Claude" in the settings (milestone M5-C, docs/milestones/M5-oauth.md, App): the way that needs no token. Claude Code
 * adds the server without a header and signs in from the terminal; claude.ai and Claude Desktop add a custom connector with the
 * address. The address is the MCP endpoint's own `resource` (RFC 9728), so the page shows it exactly as Claude must receive it.
 */
export function ConnectClaudeSection() {
  const t = useT();
  const serverUrl = useServerUrl();
  const address = useMcpAddress(serverUrl);

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast.success(t('common.copied'));
    } catch {
      toast.error(t('common.copyFailed'));
    }
  }

  return (
    <div className="flex flex-col gap-6">
      <Card>
        <CardHeader>
          <CardTitle>{t('connect.title')}</CardTitle>
          <CardDescription>{t('connect.description')}</CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-6">
          {address.isPending ? <Skeleton className="h-16 w-full" /> : null}
          {address.isError ? (
            <div className="flex flex-col gap-3">
              <p role="alert" className="text-sm text-destructive">
                {t('connect.loadFailed')}
              </p>
              <Button variant="outline" className="w-fit" onClick={() => void address.refetch()}>
                {t('common.retry')}
              </Button>
            </div>
          ) : null}
          {address.isSuccess ? (
            <>
              <div className="flex flex-col gap-2">
                <Label htmlFor="connect-claude-address">{t('claude.address')}</Label>
                <div className="flex flex-col gap-2 sm:flex-row">
                  <Input
                    id="connect-claude-address"
                    readOnly
                    value={address.data}
                    className="font-mono text-xs"
                    onFocus={(event) => event.currentTarget.select()}
                  />
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => {
                      void copy(address.data);
                    }}
                  >
                    <Copy aria-hidden="true" />
                    {t('claude.copyAddress')}
                  </Button>
                </div>
                <p className="text-xs text-muted-foreground">{t('connect.addressHint')}</p>
              </div>
              {isPublicHttpsAddress(address.data) ? null : (
                <div className="flex flex-col gap-1 rounded-lg border border-border bg-muted/40 p-4">
                  <p className="font-medium">{t('connect.notPublic.title')}</p>
                  <p className="text-sm text-muted-foreground">
                    {t('connect.notPublic.description')}
                  </p>
                </div>
              )}
            </>
          ) : null}
          <p className="text-sm text-muted-foreground">{t('connect.lifetime')}</p>
        </CardContent>
      </Card>

      {address.isSuccess ? (
        <>
          <Card>
            <CardHeader>
              <CardTitle>{t('connect.code.title')}</CardTitle>
            </CardHeader>
            <CardContent className="flex flex-col gap-6">
              <ol className="list-decimal space-y-6 pl-5 text-sm">
                <li>
                  <div className="flex flex-col gap-2">
                    <span>{t('connect.code.add')}</span>
                    <CommandBlock
                      text={`claude mcp add --transport http ${SERVER_NAME} ${address.data}`}
                      label={t('claude.copyCommand')}
                      onCopy={(text) => void copy(text)}
                    />
                  </div>
                </li>
                <li>
                  <div className="flex flex-col gap-2">
                    <span>{t('connect.code.login')}</span>
                    <CommandBlock
                      text={`claude mcp login ${SERVER_NAME}`}
                      label={t('connect.code.copyLogin')}
                      onCopy={(text) => void copy(text)}
                    />
                  </div>
                </li>
              </ol>
            </CardContent>
          </Card>

          <Card>
            <CardHeader>
              <CardTitle>{t('connect.web.title')}</CardTitle>
            </CardHeader>
            <CardContent className="flex flex-col gap-3 text-sm">
              <ol className="list-decimal space-y-2 pl-5">
                <li>{t('connect.web.add')}</li>
                <li>{t('connect.web.approve')}</li>
              </ol>
              <p className="text-muted-foreground">{t('connect.web.team')}</p>
            </CardContent>
          </Card>
        </>
      ) : null}
    </div>
  );
}

/** A command or a snippet on the screen, with its copy button under it. */
function CommandBlock({
  text,
  label,
  onCopy,
}: {
  text: string;
  label: string;
  onCopy: (text: string) => void;
}) {
  return (
    <div className="flex flex-col gap-2">
      <pre className="rounded-md bg-muted p-3 font-mono text-xs break-words whitespace-pre-wrap">
        <code>{text}</code>
      </pre>
      <Button
        type="button"
        variant="outline"
        size="sm"
        className="self-start"
        onClick={() => onCopy(text)}
      >
        <Copy aria-hidden="true" />
        {label}
      </Button>
    </div>
  );
}
