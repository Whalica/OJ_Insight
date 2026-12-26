import { QojLoginButton, QojLoginHint } from './QojLogin';
import { useEffect, useRef, useState } from 'react';
import { ArrowRight, BarChart3, BookOpen, Check, ChevronLeft, Download, RefreshCw, ShieldCheck, Sparkles, X } from 'lucide-react';
import PlatformIcon from './PlatformIcon';
import { PLATFORM_META, PLATFORM_ORDER } from '../lib/platforms';
import { useI18n } from '../lib/i18n';
import type { AccountMap } from '../lib/ui';
import type { AccountConfig, Platform, SyncStatus } from '../types';
import { api } from '../services/api';
import type { Page } from '../lib/navigation';

interface Props {
  step: number;
  onStep: (step: number) => void;
  accounts: AccountMap;
  statuses: SyncStatus[];
  syncing: string | null;
  progress: { done: number; total: number; partial: number; failed: number } | null;
  onSaved: () => Promise<unknown>;
  onSync: () => Promise<void>;
  onFinish: (page?: Page) => void;
}

const steps = ['欢迎使用', '连接账号', '首次同步', '开始探索'];

export default function OnboardingWizard({ step, onStep, accounts, statuses, syncing, progress, onSaved, onSync, onFinish }: Props) {
  const { t } = useI18n();
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const lock = useRef(false);
  const [platform, setPlatform] = useState<Platform>('codeforces');
  const [drafts, setDrafts] = useState<Partial<Record<Platform, { account: string; secret: string }>>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [attempted, setAttempted] = useState(false);
  const [pendingRefresh, setPendingRefresh] = useState(false);
  const configured = PLATFORM_ORDER.filter((p) => accounts[p].some((entry) => entry.account.trim()));
  const syncSucceeded = attempted && !error && configured.length > 0 && configured.every((p) => {
    const rows = statuses.filter((entry) => entry.platform === p);
    return rows.length > 0 && rows.every((entry) => entry.status === 'ok');
  });
  const existing = PLATFORM_ORDER.flatMap((p) => accounts[p]).filter((entry) => entry.account.trim());
  const working = busy || !!syncing;
  const draft = drafts[platform] || { account: '', secret: '' };
  const hasDraft = Object.values(drafts).some((entry) => entry?.account.trim());
  const change = (key: 'account' | 'secret', value: string) => {
    setError('');
    setDrafts((current) => ({ ...current, [platform]: { ...(current[platform] || { account: '', secret: '' }), [key]: value } }));
  };

  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    const overflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => { element.close(); document.body.style.overflow = overflow; };
  }, []);
  useEffect(() => { heading.current?.focus(); setError(''); }, [step]);

  const save = async () => {
    if (lock.current || working) return;
    const additions: AccountConfig[] = [];
    for (const p of PLATFORM_ORDER) {
      const entry = drafts[p];
      const account = entry?.account.trim() || '';
      if (!account) continue;
      if (/\s|:\/\//.test(account) || (p === 'nowcoder' && !/^\d+$/.test(account))) {
        setError(t('请按提示填写 {platform} 的账号 ID，不要粘贴完整主页链接。', { platform: PLATFORM_META[p].name })); return;
      }
      if (accounts[p].some((value) => value.account.toLowerCase() === account.toLowerCase())) {
        setError(t('{platform} 的这个账号已连接，无需重复添加。', { platform: PLATFORM_META[p].name })); return;
      }
      additions.push({ platform: p, account, secret: entry!.secret.trim() });
    }
    if (!pendingRefresh && !existing.length && !additions.length) { setError(t('请至少填写一个平台账号，或选择稍后设置。')); return; }
    lock.current = true; setBusy(true); setError('');
    try {
      if (additions.length && !pendingRefresh) {
        // Read the current database before merging; replay never removes other IDs.
        const latest = await api.getAccounts();
        if (additions.some((entry) => latest.some((value) => value.platform === entry.platform && value.account.toLowerCase() === entry.account.toLowerCase()))) {
          throw new Error(t('账号列表已变化，请重新打开向导后继续。'));
        }
        await api.saveAllAccounts([...latest, ...additions]);
        setPendingRefresh(true);
        // Clear saved drafts even if the following refresh fails, avoiding duplicate saves.
        setDrafts({});
      }
      await onSaved();
      setPendingRefresh(false);
      onStep(2);
    } catch (cause) { setError(String(cause)); }
    finally { lock.current = false; setBusy(false); }
  };

  const sync = async () => {
    if (lock.current || working) return;
    lock.current = true; setBusy(true); setError(''); setAttempted(true);
    try { await onSync(); } catch (cause) { setError(String(cause)); }
    finally { lock.current = false; setBusy(false); }
  };

  return <dialog ref={dialog} className="onboarding-dialog" aria-labelledby="onboarding-title" aria-describedby="onboarding-description" onCancel={(event) => { event.preventDefault(); if (!working) onFinish(); }} onKeyDown={(event) => {
    if (event.key !== 'Tab') return;
    const controls = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), a[href], select:not([disabled])')).filter((element) => element.getClientRects().length);
    const first = controls[0]; const last = controls[controls.length - 1];
    if (!first) { event.preventDefault(); heading.current?.focus(); return; }
    const active = document.activeElement as HTMLElement;
    if (!controls.includes(active) || event.shiftKey && active === first || !event.shiftKey && active === last) {
      event.preventDefault(); (event.shiftKey ? last : first).focus();
    }
  }}>
    <div className="onboarding-header"><span><Sparkles size={16} /> OJ Insight</span><button className="onboarding-close" aria-label={t('跳过向导')} disabled={working} onClick={() => onFinish()}><X size={18} /></button></div>
    <ol className="onboarding-steps" aria-label={t('用户向导进度')}>{steps.map((label, index) => <li key={label} className={index === step ? 'current' : index < step ? 'done' : ''} aria-current={index === step ? 'step' : undefined}><span>{index < step ? <Check size={13} /> : index + 1}</span>{t(label)}</li>)}</ol>
    <div className="onboarding-body">
      <h2 id="onboarding-title" ref={heading} tabIndex={-1}>{t(['把训练轨迹汇到一起', '先连接一个常用 OJ', '把已有训练记录带进来', '准备好，开始你的训练'][step])}</h2>
      <p id="onboarding-description">{t([
        '连接常用平台，在本机查看训练进度。',
        '可选择多个平台，保存后再同步。',
        '首次同步可能需要几分钟，之后可离线查看。',
        '可在「设置 → 个性化」重新打开向导。',
      ][step])}</p>
      {step === 0 && <><div className="onboarding-features">
        <article><BarChart3 size={22} /><strong>{t('看见进步')}</strong><p>{t('汇总 AC、活动热力图和 Rating，保留各平台的难度体系。')}</p></article>
        <article><BookOpen size={22} /><strong>{t('安排训练')}</strong><p>{t('整理跨平台题单，创建模拟赛，用解题手记记录思路。')}</p></article>
        <article><ShieldCheck size={22} /><strong>{t('数据留在本机')}</strong><p>{t('无需注册 OJI 账号。平台账号和登录凭据仅保存在本机。')}</p></article>
      </div></>}
      {step === 1 && <>
        {!!existing.length && <div className="onboarding-note"><strong>{t('已连接账号')}</strong><div className="onboarding-connected">{existing.map((entry) => <span key={`${entry.platform}:${entry.account}`}><PlatformIcon platform={entry.platform} />{entry.account}</span>)}</div></div>}
        <div className="onboarding-platforms" aria-label={t('选择平台')}>{PLATFORM_ORDER.map((p) => <button key={p} disabled={working || pendingRefresh} aria-pressed={platform === p} className={platform === p ? 'active' : ''} onClick={() => { setPlatform(p); setError(''); }}><PlatformIcon platform={p} />{PLATFORM_META[p].name}{drafts[p]?.account.trim() && <Check size={14} aria-label={t('已填写')} />}</button>)}</div>
        <div className="onboarding-account">
          <div className="onboarding-account-head">
            <label htmlFor="onboarding-account">{PLATFORM_META[platform].name} · {t('账号 ID')}</label>
            {platform === 'qoj' && <div className="account-card-actions"><QojLoginButton disabled={working || pendingRefresh} onError={setError} /></div>}
          </div>
          <input id="onboarding-account" value={draft.account} onChange={(event) => change('account', event.target.value)} placeholder={t(PLATFORM_META[platform].accountHint)} disabled={working || pendingRefresh} autoComplete="off" spellCheck={false} />
          {platform !== 'codeforces' && PLATFORM_META[platform].secretHint && <><label htmlFor="onboarding-cookie">{t(platform === 'qoj' ? 'Cookie（同步和 VP 复盘必填）' : 'Cookie（可选）')}</label><input id="onboarding-cookie" type="password" value={draft.secret} onChange={(event) => change('secret', event.target.value)} placeholder={platform === 'qoj' ? undefined : t(PLATFORM_META[platform].secretHint!)} disabled={working || pendingRefresh} autoComplete="off" /></>}
          {platform === 'qoj' && <QojLoginHint />}
          {platform === 'codeforces' && <p>{t('公开记录只需填写 Handle。')}</p>}
        </div>
      </>}
      {step === 2 && <>
        <div className="onboarding-sync-list" aria-live="polite">{configured.map((p) => {
          const rows = statuses.filter((value) => value.platform === p);
          const status = rows.find((value) => value.status === 'error' || value.status === 'auth_required' || value.status === 'warning') || rows[0];
          return <article key={p}><PlatformIcon platform={p} /><div><strong>{PLATFORM_META[p].name}</strong><span>{accounts[p].map((entry) => entry.account).join(' · ')}</span></div><div className="onboarding-sync-status"><strong>{syncing === p || syncing === 'all' && status?.status === 'syncing' ? t('同步中') : t(status?.status === 'ok' ? '同步成功' : status?.status === 'warning' ? '部分数据可用' : status?.status === 'auth_required' ? '需要登录' : status?.status === 'error' ? '同步失败，可重试' : '等待同步')}</strong>{status?.message && <span>{status.message}</span>}</div></article>;
        })}</div>
        {working && progress && <div className="onboarding-progress" role="status"><span>{t('已检查 {done} / {total} 个平台', { done: progress.done, total: progress.total })}</span><progress max={Math.max(1, progress.total)} value={progress.done} /></div>}
        {attempted && !working && !syncSucceeded && <div className="onboarding-note">{t('已保留原有记录。请在设置中检查账号后重试。')}</div>}
      </>}
      {step === 3 && <div className="onboarding-explore">
        {([
          ['overview', BarChart3, '总览', '切换平台和时间范围；点击活动砖查看当天记录。'],
          ['problem-sets', BookOpen, '题单', '从推荐题单收藏本地副本，或创建自己的训练题单。'],
          ['export', Download, '导出', '把活动热力图导出为 PNG 或 SVG。'],
        ] as const).map(([page, Icon, title, description]) => <button key={page} onClick={() => onFinish(page)}><Icon size={22} /><div><strong>{t(title)}</strong><span>{t(description)}</span></div><ArrowRight size={18} /></button>)}
      </div>}
      {error && <p className="onboarding-error" role="alert">{error}</p>}
    </div>
    <footer className="onboarding-footer"><button className="onboarding-secondary" disabled={working} onClick={() => step ? onStep(step === 3 && !configured.length ? 1 : step - 1) : onFinish()}>{step ? <ChevronLeft size={16} /> : null}{t(step ? '上一步' : '稍后设置')}</button><div>
      {step === 1 && <button className="onboarding-secondary" disabled={working} onClick={() => onStep(3)}>{t('稍后连接')}</button>}
      {step === 2 && <button className="onboarding-secondary" disabled={working} onClick={() => syncSucceeded ? void sync() : onStep(3)}>{t(syncSucceeded ? '重新同步' : attempted ? '继续探索' : '稍后同步')}</button>}
      <button className="primary" disabled={working || step === 1 && !pendingRefresh && !existing.length && !hasDraft || step === 2 && !configured.length} onClick={() => step === 0 ? onStep(1) : step === 1 ? void save() : step === 2 ? syncSucceeded ? onStep(3) : void sync() : onFinish('overview')}>
        {working ? <RefreshCw className="spin" size={16} /> : step === 2 && !syncSucceeded ? <RefreshCw size={16} /> : <ArrowRight size={16} />}{t(working ? '处理中…' : step === 0 ? '开始设置' : step === 1 ? '保存并继续' : step === 2 ? syncSucceeded ? '继续探索' : attempted ? '重新同步' : '开始同步' : '进入总览')}
      </button>
    </div></footer>
  </dialog>;
}
