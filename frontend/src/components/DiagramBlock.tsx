// cb4: a ```mermaid block in a finished reply, drawn as a diagram in the code block's own frame. The header keeps Copy
// (the source) and adds Show source / Show diagram. Until mermaid has drawn it the block is the plain code block, and a
// diagram that can't be drawn stays the code block with one quiet line: never a blank box, never an error overlay.
import React, { useEffect, useRef, useState } from 'react';
import { Code2, Workflow } from 'lucide-react';
import { CodeBlock } from './CodeBlock';
import { Diagram, diagramDrawn, drawDiagram, useTheme } from '../richReply';

export const DIAGRAM_FAILED = 'Couldn’t draw this diagram. Showing its source.';
/** A wide diagram shrinks to fit down to this scale; below it, the body scrolls sideways (Mira's design note). */
export const DIAGRAM_MIN_SCALE = 0.75;

const toggleClass =
  'flex items-center gap-1 px-2 py-0.5 sm:py-1.5 sm:-my-1 rounded text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-400 cursor-pointer';

/** A one-line summary for screen readers: the diagram's kind, from its first word. */
function diagramLabel(source: string): string {
  const kind = /^\s*(?:%%[^\n]*\n\s*)*([a-zA-Z-]+)/.exec(source)?.[1]?.toLowerCase() ?? '';
  const name: Record<string, string> = {
    flowchart: 'Flowchart',
    graph: 'Flowchart',
    sequencediagram: 'Sequence diagram',
    classdiagram: 'Class diagram',
    statediagram: 'State diagram',
    'statediagram-v2': 'State diagram',
    erdiagram: 'Entity diagram',
    gantt: 'Gantt chart',
    pie: 'Pie chart',
    mindmap: 'Mind map',
    timeline: 'Timeline',
    journey: 'Journey',
    gitgraph: 'Git graph',
  };
  return `${name[kind] ?? 'Diagram'}. Its source is under Show source.`;
}

export const DiagramBlock: React.FC<{ value: string }> = ({ value }) => {
  const theme = useTheme();
  // undefined: not drawn yet (the code block shows); null: couldn't be drawn.
  const [diagram, setDiagram] = useState<Diagram | null | undefined>(() => diagramDrawn(value, theme));
  const [source, setSource] = useState(false);

  useEffect(() => {
    const now = diagramDrawn(value, theme);
    if (now !== undefined) {
      setDiagram(now);
      return;
    }
    let live = true;
    void drawDiagram(value, theme).then((d) => live && setDiagram(d));
    return () => {
      live = false;
    };
  }, [value, theme]);

  // The body is a tab stop only when it scrolls sideways.
  const body = useRef<HTMLDivElement>(null);
  const [scrolls, setScrolls] = useState(false);
  useEffect(() => {
    const el = body.current;
    if (!el) return;
    const check = () => setScrolls(el.scrollWidth > el.clientWidth + 1);
    check();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(check);
    ro.observe(el);
    return () => ro.disconnect();
  }, [diagram, source]);

  const frame = {
    language: 'mermaid',
    value,
    label: 'diagram',
    icon: <Workflow size={12} className="text-zinc-500" aria-hidden="true" />,
    copyTitle: 'Copy diagram source',
  };
  // Until it's drawn, the reply shows the plain code block; a diagram that can't be drawn keeps it, with one line.
  if (diagram === null) return <CodeBlock {...frame} note={DIAGRAM_FAILED} />;
  if (diagram === undefined) return <CodeBlock language="mermaid" value={value} />;

  const toggle = (
    <button type="button" onClick={() => setSource(!source)} className={toggleClass}>
      {source ? <Workflow size={12} aria-hidden="true" /> : <Code2 size={12} aria-hidden="true" />}
      <span>{source ? 'Show diagram' : 'Show source'}</span>
    </button>
  );
  if (source) return <CodeBlock {...frame} actions={toggle} />;
  return (
    <CodeBlock {...frame} actions={toggle}>
      <div
        ref={body}
        tabIndex={scrolls ? 0 : undefined}
        role="region"
        aria-label="Diagram"
        className="overflow-x-auto p-3.5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-sky-400"
      >
        <img
          src={diagram.src}
          width={diagram.width}
          height={diagram.height}
          alt={diagramLabel(value)}
          data-diagram=""
          style={{ minWidth: Math.round(diagram.width * DIAGRAM_MIN_SCALE) }}
          className="mx-auto block h-auto max-w-full motion-safe:animate-[kw-opacity-in_150ms_ease-out_both]"
          draggable={false}
        />
      </div>
    </CodeBlock>
  );
};
