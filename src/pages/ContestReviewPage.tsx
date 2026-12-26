import PageTitle from '../components/HeadingHelp';
import { useEffect, useState } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { AlertTriangle, Archive, ExternalLink, FileSearch, LoaderCircle, Settings } from 'lucide-react';

import { PLATFORM_META } from '../lib/platforms';
import { api } from '../services/api';
import type { ContestReviewPreview, Platform } from '../types';
import type { AccountMap } from '../lib/ui';

const SUPPORTED: Platform[] = ['atcoder', 'codeforces'];
const NO_ACCOUNTS: NonNullable<AccountMap[Platform]> = [];

function safeName(value: string) {
  return value.replace(/[<>:"/\\|?*\u0000-\u001f]/g, '-').replace(/\s+/g, '-').replace(/-+/g, '-').slice(0, 80);
}

export default function ContestReviewPage({ accounts, notify, onOpenSettings, qojVp = false, embedded = false }: { accounts: AccountMap; notify: (message: string) => void; onOpenSettings: () => void; qojVp?: boolean; embedded?: boolean }) {
  const [platform, setPlatform] = useState<Platform>(qojVp ? 'qoj' : 'atcoder');
  const [account, setAccount] = useState('');
  const [contestInput, setContestInput] = useState('');
  const [includePostContest, setIncludePostContest] = useState(false);
  const [preview, setPreview] = useState<ContestReviewPreview | null>(null);
  const [checking, setChecking] = useState(false);
  const [generating, setGenerating] = useState(false);
  const platformAccounts = accounts[platform] || NO_ACCOUNTS;
  const isCodeforces = platform === 'codeforces';
  const busy = checking || generating;
  const needsLogin = qojVp && !platformAccounts.find(entry => entry.account === account)?.secret.trim();
  const canCheck = !needsLogin && !!account.trim() && !!contestInput.trim() && !busy;

  useEffect(() => {
    setAccount((current) => platformAccounts.some((entry) => entry.account === current) ? current : platformAccounts[0]?.account || '');
    setPreview(null);
  }, [platform, platformAccounts]);
  useEffect(() => { setPreview(null); }, [account, contestInput, includePostContest]);

  const inspect = async () => {
    if (!canCheck) return;
    setChecking(true);
    try {
      const result = await api.inspectContestReview(platform, account, contestInput.trim(), includePostContest);
      setPreview(result);
    } catch (error) { notify(String(error)); }
    finally { setChecking(false); }
  };

  const generate = async () => {
    if (!preview || busy) return;
    const filename = `OJ-Insight-Review-${PLATFORM_META[platform].short}-${safeName(preview.contestId)}-${safeName(account)}.zip`;
    setGenerating(true);
    try {
      const path = await save({ defaultPath: filename, filters: [{ name: 'ZIP 复盘包', extensions: ['zip'] }] });
      if (!path) return;
      const result = await api.generateContestReview(platform, account, contestInput.trim(), includePostContest, path);
      notify(`复盘包已生成：${result.submissionCount} 次提交，${result.codeCount} 份代码`);
      setPreview((current) => current ? { ...current, completeness: result.completeness, notes: result.notes } : current);
    } catch (error) { notify(String(error)); }
    finally { setGenerating(false); }
  };

  return <>
    {!embedded && <header className="topbar"><div><small lang="en">CONTEST REVIEW PACKAGE</small><PageTitle title="比赛复盘" description="导出比赛题目、提交和可用源码。" /></div></header>}
    <section className={qojVp ? 'review-builder qoj-vp-review' : 'review-builder'}>
      <div className="panel review-form">
        <header>
          <h2>{qojVp ? '选择 QOJ 虚拟参赛' : '选择比赛'}</h2>
          <button type="button" onClick={onOpenSettings} disabled={busy}>
            <Settings size={14} />{!account || needsLogin ? '前往配置' : '账号设置'}
          </button>
        </header>
        {!qojVp && <div className="review-platform-picker">
          <span id="review-platform-label">OJ</span>
          <div className="review-platforms" role="group" aria-labelledby="review-platform-label">
            {SUPPORTED.map((item) => <button key={item} type="button" className={platform === item ? 'active' : ''} aria-pressed={platform === item} disabled={busy} onClick={() => setPlatform(item)}><i style={{ background: PLATFORM_META[item].accent }} />{PLATFORM_META[item].name}</button>)}
          </div>
        </div>}
        <div className="review-fields">
          <label><span>账号</span><select value={account} onChange={(event) => setAccount(event.target.value)} disabled={busy || !platformAccounts.length}><option value="">{platformAccounts.length ? '选择账号' : '请先在设置中配置账号'}</option>{platformAccounts.map((entry) => <option key={entry.account} value={entry.account}>{entry.account}</option>)}</select></label>
          <label><span>比赛 ID 或链接</span><input value={contestInput} onChange={(event) => setContestInput(event.target.value)} placeholder={qojVp ? '例如 2513 或 QOJ 比赛链接' : isCodeforces ? '例如 2248 或比赛链接' : '例如 abc380 或比赛链接'} disabled={busy} /></label>
        </div>
        {account && needsLogin && <p className="review-login-status" role="status">请在账号设置中补充 QOJ 登录 Cookie。</p>}
        <label className="review-post-option"><input type="checkbox" disabled={busy} checked={includePostContest} onChange={(event) => setIncludePostContest(event.target.checked)} /><i /><span><strong>包含赛后补题</strong>{qojVp && <small>单列 VP 开始后的非 VP 提交</small>}</span></label>
        <button className="primary review-check" disabled={!canCheck} onClick={() => void inspect()}>{checking ? <LoaderCircle className="spin" size={16} /> : <FileSearch size={16} />}{checking ? '正在检查比赛…' : '检查比赛'}</button>
      </div>

      <div className={`panel review-preview ${preview ? 'ready' : ''}`}>
        {!preview ? <div className="review-empty"><Archive size={30} /><strong>{checking ? '正在读取比赛…' : '复盘包预览'}</strong>{qojVp && <span>仅支持个人主页中有记录的 VP</span>}</div> : <>
          <header><div><h2>{preview.contestName}</h2><p>{PLATFORM_META[preview.platform].name} · {preview.account} · {preview.contestId}</p></div><div className="review-preview-actions"><button type="button" onClick={() => void api.openExternal(preview.contestUrl)}>打开比赛<ExternalLink size={13} /></button><span className={preview.completeness === 'complete' ? 'complete' : 'partial'}>{preview.completeness === 'complete' ? '数据可用' : '部分可用'}</span></div></header>
          <div className="review-stats"><div><small>题目</small><strong>{preview.problemCount}</strong></div><div><small>提交</small><strong>{preview.submissionCount}</strong></div><div><small>代码</small><strong>{preview.codeAvailable ? '生成时获取' : '不可用'}</strong></div></div>
          {qojVp && preview.startEpoch != null && <p>VP 开始时间（北京时间） {new Date(preview.startEpoch * 1000).toLocaleString('zh-CN', { timeZone: 'Asia/Shanghai', hour12: false })}</p>}
          {preview.notes.length > 0 && <div className="review-notes">{preview.notes.map((note) => <p key={note}><AlertTriangle size={13} />{note}</p>)}</div>}
          <details className="review-package">
            <summary>复盘包内容 · 4 份 Markdown</summary>
            <span>00-START-HERE · 01-CONTEST · 02-PROBLEMS · 03-SUBMISSIONS</span>
          </details>
          <button className="primary" disabled={busy} onClick={() => void generate()}>{generating ? <LoaderCircle className="spin" size={16} /> : <Archive size={16} />}{generating ? '正在获取代码并打包…' : '生成复盘包'}</button>
        </>}
      </div>
    </section>
  </>;
}
