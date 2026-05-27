export interface SSEEvent {
  type: string;
  data: string;
}

function parseSSE(raw: string): SSEEvent[] {
  const events: SSEEvent[] = [];
  const lines = raw.split('\n');
  let currentType = '';
  let currentData = '';
  for (const line of lines) {
    if (line.startsWith('event: ')) {
      currentType = line.slice(7);
    } else if (line.startsWith('data: ')) {
      currentData += line.slice(6);
    } else if (line === '' && (currentType || currentData)) {
      events.push({ type: currentType || 'message', data: currentData });
      currentType = '';
      currentData = '';
    }
  }
  return events;
}

export async function* askQuestion(
  projectId: string,
  question: string,
  signal?: AbortSignal,
): AsyncGenerator<SSEEvent> {
  const res = await fetch(`/api/projects/${projectId}/ask`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ question }),
    signal,
  });

  if (!res.ok) throw new Error(`ask failed: ${res.statusText}`);

  const reader = res.body!.getReader();
  const decoder = new TextDecoder();
  let buffer = '';

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const events = parseSSE(buffer);
    for (const event of events) {
      yield event;
    }
    buffer = buffer.includes('\n\n') ? '' : buffer;
  }
}
