import { useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { CircleHelp } from 'lucide-react';
import { useI18n } from '../lib/i18n';

export function HeadingHelp({ label, description, title }: { label: string; description: string; title?: string }) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [position, setPosition] = useState<{ left: number; top?: number; bottom?: number } | null>(null);
  const tooltipId = useId();
  useEffect(() => {
    if (!position) return;
    const close = () => setPosition(null);
    const escape = (event: KeyboardEvent) => { if (event.key === 'Escape') close(); };
    const outside = (event: PointerEvent) => { if (!trigger.current?.contains(event.target as Node)) close(); };
    window.addEventListener('resize', close);
    document.addEventListener('scroll', close, true);
    document.addEventListener('keydown', escape);
    document.addEventListener('pointerdown', outside);
    return () => {
      window.removeEventListener('resize', close);
      document.removeEventListener('scroll', close, true);
      document.removeEventListener('keydown', escape);
      document.removeEventListener('pointerdown', outside);
    };
  }, [position]);

  const show = (button: HTMLButtonElement) => {
    const rect = button.getBoundingClientRect();
    const width = Math.min(380, window.innerWidth - 24);
    const above = rect.bottom + 180 > window.innerHeight && rect.top > 180;
    setPosition({
      left: Math.max(12, Math.min(rect.left, window.innerWidth - width - 12)),
      top: above ? undefined : rect.bottom + 8,
      bottom: above ? window.innerHeight - rect.top + 8 : undefined,
    });
  };
  return <>
    <button ref={trigger} type="button" className="heading-help-button" aria-label={label} aria-describedby={position ? tooltipId : undefined}
      onMouseEnter={(event) => show(event.currentTarget)} onMouseLeave={() => setPosition(null)}
      onFocus={(event) => show(event.currentTarget)} onBlur={() => setPosition(null)}
      onClick={(event) => show(event.currentTarget)}><CircleHelp size={16} aria-hidden="true" /></button>
    {position && createPortal(<div id={tooltipId} className="heading-help-card" role="tooltip" style={position}>
      {title && <strong>{title}</strong>}<p>{description}</p>
    </div>, document.body)}
  </>;
}

export default function PageTitle({ title, description, lang, level = 'h1' }: {
  title: string;
  description: string;
  lang?: string;
  level?: 'h1' | 'h2';
}) {
  const Heading = level;
  const { t } = useI18n();
  return <div className="page-title-row">
    <Heading lang={lang}>{t(title)}</Heading>
    <HeadingHelp label={t(title) + ' · ' + t('使用说明')} description={t(description)} />
  </div>;
}
