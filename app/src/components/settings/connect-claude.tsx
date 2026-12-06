'use client';

import { Copy } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { useServerUrl } from '@/lib/api/server-url';
import { useT } from '@/lib/i18n/i18n-provider';

/** The name Claude knows the server by: the `taskel` of every tool name the MCP server answers with. */
export const SERVER_NAME = 'taskel';

/** Where a token goes until one is created: the value is shown only once, when it is created. */
const TOKEN_PLACEHOLDER = '<token>';

/**
 * "Connect Claude" on the token page (docs/milestones/M2-work-and-mcp.md, App): the address of the MCP server, the Claude
 * Code command and the `.mcp.json` snippet, each with a copy button. The commands carry the token that was just created,
 * and a placeholder otherwise.
 */
export function ConnectClaudeCard({ token }: { token: string | null }) {
  const t = useT();
  const serverUrl = useServerUrl();
  const mcpUrl = `${serverUrl}/mcp`;
  const secret = token ?? TOKEN_PLACEHOLDER;
  const command = `claude mcp add --transport http ${SERVER_NAME} ${mcpUrl} --header "Authorization: Bearer ${secret}"`;
  const config = JSON.stringify(
    {
      mcpServers: {
        [SERVER_NAME]: {
          type: 'http',
          url: mcpUrl,
          headers: { Authorization: `Bearer ${secret}` },
        },
      },
    },
    null,
    2,
  );

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast.success(t('common.copied'));
    } catch {
      toast.error(t('common.copyFailed'));
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('claude.title')}</CardTitle>
        <CardDescription>{t('claude.description')}</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-col gap-6">
        <p className="text-sm text-muted-foreground">
          {token ? t('claude.tokenIncluded') : t('claude.tokenPlaceholder')}
        </p>

        <div className="flex flex-col gap-2">
          <Label htmlFor="claude-mcp-address">{t('claude.address')}</Label>
          <div className="flex flex-col gap-2 sm:flex-row">
            <Input
              id="claude-mcp-address"
              readOnly
              value={mcpUrl}
              className="font-mono text-xs"
              onFocus={(event) => event.currentTarget.select()}
            />
            <Button
              type="button"
              variant="outline"
              onClick={() => {
                void copy(mcpUrl);
              }}
            >
              <Copy aria-hidden="true" />
              {t('claude.copyAddress')}
            </Button>
          </div>
        </div>

        <div className="flex flex-col gap-2">
          <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
            <h2 className="text-sm font-medium">{t('claude.command')}</h2>
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="self-start sm:self-auto"
              onClick={() => {
                void copy(command);
              }}
            >
              <Copy aria-hidden="true" />
              {t('claude.copyCommand')}
            </Button>
          </div>
          <p className="text-xs text-muted-foreground">{t('claude.commandHint')}</p>
          <pre className="rounded-md bg-muted p-3 font-mono text-xs break-words whitespace-pre-wrap">
            <code>{command}</code>
          </pre>
        </div>

        <div className="flex flex-col gap-2">
          <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
            <h2 className="text-sm font-medium">{t('claude.config')}</h2>
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="self-start sm:self-auto"
              onClick={() => {
                void copy(config);
              }}
            >
              <Copy aria-hidden="true" />
              {t('claude.copyConfig')}
            </Button>
          </div>
          <p className="text-xs text-muted-foreground">{t('claude.configHint')}</p>
          <pre className="rounded-md bg-muted p-3 font-mono text-xs break-words whitespace-pre-wrap">
            <code>{config}</code>
          </pre>
        </div>
      </CardContent>
    </Card>
  );
}
