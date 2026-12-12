import { useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Send, Square, Trash2 } from 'lucide-react';
import { api } from '@/lib/api';
import { useI18n } from '@/lib/i18n';
import { PageHeader } from '@/components/layout/AppShell';
import { Button, Card, CardBody, CardHeader, Combobox, Field, Input, Switch, Textarea } from '@/components/ui';
import type { Paged } from '@/lib/types';

interface Message {
  role: 'system' | 'user' | 'assistant';
  content: string;
}

interface ModelItem {
  model_name: string;
}

/**
 * 在线调试。
 *
 * 直接打 `/v1/chat/completions`（走真实转发链路），用 `fetch` + `ReadableStream`
 * 手工解析 SSE——这样能验证「流式是否真的逐帧到达」，而不是看一个假动画。
 */
export function PlaygroundPage() {
  const { t } = useI18n();
  const [key, setKey] = useState(() => localStorage.getItem('nac.playground.key') ?? '');
  const [model, setModel] = useState('');
  const [system, setSystem] = useState('');
  const [prompt, setPrompt] = useState('用一句话解释什么是 API 网关。');
  const [stream, setStream] = useState(true);
  const [output, setOutput] = useState('');
  const [usage, setUsage] = useState<{ prompt: number; completion: number } | null>(null);
  const [running, setRunning] = useState(false);
  const abortRef = useRef<AbortController | null>(null);

  const { data: models } = useQuery({
    queryKey: ['pg-models'],
    queryFn: () => api.get<Paged<ModelItem>>('/api/models', { page_size: 200 }),
  });

  const send = async () => {
    if (!key.trim()) {
      setOutput('请先填写 sk- 令牌');
      return;
    }
    if (!model) {
      setOutput('请选择模型');
      return;
    }
    localStorage.setItem('nac.playground.key', key.trim());
    setRunning(true);
    setOutput('');
    setUsage(null);

    const messages: Message[] = [];
    if (system.trim()) messages.push({ role: 'system', content: system });
    messages.push({ role: 'user', content: prompt });

    const ctrl = new AbortController();
    abortRef.current = ctrl;

    try {
      const resp = await fetch('/v1/chat/completions', {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Authorization: `Bearer ${key.trim()}`,
        },
        body: JSON.stringify({ model, messages, stream }),
        signal: ctrl.signal,
      });

      if (!resp.ok) {
        const body = await resp.text();
        setOutput(`HTTP ${resp.status}\n${body}`);
        return;
      }

      if (!stream) {
        const data = (await resp.json()) as {
          choices?: Array<{ message?: { content?: string } }>;
          usage?: { prompt_tokens?: number; completion_tokens?: number };
        };
        setOutput(data.choices?.[0]?.message?.content ?? JSON.stringify(data, null, 2));
        if (data.usage) {
          setUsage({
            prompt: data.usage.prompt_tokens ?? 0,
            completion: data.usage.completion_tokens ?? 0,
          });
        }
        return;
      }

      const reader = resp.body?.getReader();
      if (!reader) throw new Error('响应没有可读流');
      const decoder = new TextDecoder();
      let buf = '';
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += decoder.decode(value, { stream: true });
        // 按空行切帧，最后一段可能不完整，留在 buf 里
        const frames = buf.split('\n\n');
        buf = frames.pop() ?? '';
        for (const frame of frames) {
          for (const line of frame.split('\n')) {
            if (!line.startsWith('data:')) continue;
            const payload = line.slice(5).trim();
            if (payload === '[DONE]') continue;
            try {
              const json = JSON.parse(payload) as {
                choices?: Array<{ delta?: { content?: string } }>;
                usage?: { prompt_tokens?: number; completion_tokens?: number };
              };
              const delta = json.choices?.[0]?.delta?.content;
              if (delta) setOutput((prev) => prev + delta);
              if (json.usage) {
                setUsage({
                  prompt: json.usage.prompt_tokens ?? 0,
                  completion: json.usage.completion_tokens ?? 0,
                });
              }
            } catch {
              /* 上游偶尔发心跳/注释帧，忽略 */
            }
          }
        }
      }
    } catch (e) {
      if (e instanceof DOMException && e.name === 'AbortError') setOutput((p) => p + '\n[已中断]');
      else setOutput((p) => `${p}\n[错误] ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      setRunning(false);
      abortRef.current = null;
    }
  };

  return (
    <>
      <PageHeader title={t('nav.playground')} description={t('playground.hint')} />

      {/* 桌面端左右分栏、结果卡吸顶跟随滚动；窄屏单列堆叠，先填参数再看结果 */}
      <div className="grid gap-3 sm:gap-4 lg:grid-cols-2 lg:items-start">
        <Card>
          <CardHeader title="请求" />
          <CardBody className="space-y-3.5">
            <Field label="API Key" hint="可用令牌在「API 令牌」页创建">
              <Input
                value={key}
                onChange={(e) => setKey(e.target.value)}
                placeholder="sk-..."
                className="font-mono text-xs"
              />
            </Field>

            <Field
              label={t('common.model')}
              hint={models ? `共 ${models.items.length} 个可用` : undefined}
            >
              <Combobox
                value={model}
                onChange={setModel}
                options={(models?.items ?? []).map((m) => ({ value: m.model_name, label: m.model_name }))}
                placeholder="请选择模型"
                searchPlaceholder="搜索模型名称…"
                emptyText="没有匹配的模型"
                loading={!models}
                aria-label={t('common.model')}
              />
            </Field>

            <Field label={t('playground.system')} hint="可选">
              <Textarea
                rows={2}
                value={system}
                onChange={(e) => setSystem(e.target.value)}
                placeholder="You are a helpful assistant."
              />
            </Field>

            <Field label={t('playground.user')}>
              <Textarea
                rows={4}
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                onKeyDown={(e) => {
                  // ⌘/Ctrl + Enter 直接发送，长提示词写完不用回去够按钮
                  if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && !running) {
                    e.preventDefault();
                    void send();
                  }
                }}
                className="sm:min-h-28"
              />
            </Field>

            <div className="flex flex-col gap-2.5 border-t border-border/60 pt-3 sm:flex-row sm:items-center sm:justify-between">
              <label className="flex min-h-9 items-center gap-2 text-sm">
                <Switch checked={stream} onChange={setStream} />
                {t('playground.stream')}
              </label>
              <div className="flex gap-2 [&>button]:h-9 [&>button]:flex-1 sm:[&>button]:h-8 sm:[&>button]:flex-none">
                {running ? (
                  <Button variant="outline" onClick={() => abortRef.current?.abort()}>
                    <Square className="size-3.5" />
                    中断
                  </Button>
                ) : (
                  <Button onClick={() => void send()}>
                    <Send className="size-3.5" />
                    {t('playground.send')}
                  </Button>
                )}
              </div>
            </div>
          </CardBody>
        </Card>

        <Card className="flex flex-col lg:sticky lg:top-2 lg:min-h-[30rem]">
          <CardHeader
            title={t('playground.result')}
            actions={
              <Button size="sm" variant="ghost" onClick={() => setOutput('')} aria-label="清空">
                <Trash2 className="size-3.5" />
              </Button>
            }
          />
          <CardBody className="flex-1">
            <pre className="min-h-[13rem] whitespace-pre-wrap break-words font-mono text-[11px] leading-relaxed sm:min-h-72 sm:text-xs">
              {output || <span className="text-muted-foreground">响应会显示在这里</span>}
            </pre>
            {usage && (
              <p className="mt-3 border-t border-border pt-2 text-xs text-muted-foreground">
                prompt {usage.prompt} · completion {usage.completion} · total{' '}
                {usage.prompt + usage.completion}
              </p>
            )}
          </CardBody>
        </Card>
      </div>
    </>
  );
}
