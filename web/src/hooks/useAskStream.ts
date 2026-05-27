import { useState, useCallback, useRef } from 'react';
import { askQuestion } from '../api/analyze';

export function useAskStream(projectId: string | undefined) {
  const [status, setStatus] = useState('');
  const [sql, setSql] = useState<string | null>(null);
  const [text, setText] = useState('');
  const [result, setResult] = useState<string | null>(null);
  const [isDone, setIsDone] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const abortRef = useRef<AbortController | null>(null);

  const ask = useCallback(
    async (question: string) => {
      if (!projectId) return;
      setStatus('');
      setSql(null);
      setText('');
      setResult(null);
      setIsDone(false);
      setError(null);

      const controller = new AbortController();
      abortRef.current = controller;

      try {
        for await (const event of askQuestion(projectId, question, controller.signal)) {
          switch (event.type) {
            case 'status':
              setStatus(event.data);
              break;
            case 'sql':
              setSql(event.data);
              break;
            case 'text':
              setText((prev) => prev + event.data);
              break;
            case 'done':
              setResult(event.data);
              setIsDone(true);
              break;
            case 'error':
              setError(event.data);
              break;
          }
        }
      } catch (err: unknown) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        setError(err instanceof Error ? err.message : 'Unknown error');
      }
    },
    [projectId],
  );

  const cancel = useCallback(() => {
    abortRef.current?.abort();
  }, []);

  return { status, sql, text, result, isDone, error, ask, cancel };
}
