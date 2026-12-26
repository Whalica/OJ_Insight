import PageTitle from '../components/HeadingHelp';
import { useEffect, useState } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { AlertTriangle, Archive, CheckCircle2, ExternalLink, FileSearch, LoaderCircle, Settings, ShieldCheck } from 'lucide-react';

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
  const canCheck = !!account.trim() && !!contestInput.trim() && !busy;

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
      notify(`已识别 ${result.contestName}`);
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
    {!embedded && <header className="topbar"><div><small lang="en">CONTEST REVIEW PACKAGE</small><PageTitle title="比赛复盘" description="把比赛、提交与代码整理成统一的四文档压缩包，交给大模型后即可直接开始复盘。" /></div></header>}
    <section className={qojVp ? 'review-builder qoj-vp-review' : 'review-builder'}>
      <div className="panel review-form">
        <header><div><small lang="en">STEP 1</small><h2>选择比赛</h2></div><span><ShieldCheck size={14} />凭据不会写入复盘包</span></header>
        {!qojVp && <div className="review-platform-picker">
          <span id="review-platform-label">OJ</span>
          <div className="review-platforms" role="group" aria-labelledby="review-platform-label">
            {SUPPORTED.map((item) => <button key={item} type="button" className={platform === item ? 'active' : ''} aria-pressed={platform === item} disabled={busy} onClick={() => setPlatform(item)}><i style={{ background: PLATFORM_META[item].accent }} />{PLATFORM_META[item].name}</button>)}
          </div>
        </div>}
        <p className="review-capability"><CheckCircle2 size={14} />{qojVp ? '按 QOJ 的 VP 开始时间和场内提交标记还原时间线' : '整理题目、提交与可获取的源代码'}</p>
        <div className="review-fields">
          <label><span>账号</span><select value={account} onChange={(event) => setAccount(event.target.value)} disabled={busy || !platformAccounts.length}><option value="">{platformAccounts.length ? '选择账号' : '请先在设置中配置账号'}</option>{platformAccounts.map((entry) => <option key={entry.account} value={entry.account}>{entry.account}</option>)}</select></label>
          <label><span>比赛 ID 或链接</span><input value={contestInput} onChange={(event) => setContestInput(event.target.value)} placeholder={qojVp ? '例如 2513 或 QOJ 比赛链接' : isCodeforces ? '例如 2248 或比赛链接' : '例如 abc380 或比赛链接'} disabled={busy} /></label>
        </div>
        <div className="review-credential-guide"><div><strong>复盘账号</strong><span>{qojVp ? '请先在设置中登录 QOJ，或使用所选账号已保存的 Cookie。个人页需列出这场 VP。' : isCodeforces ? '可先复盘公开提交。已保存的账号凭据会自动用于获取源码。' : '使用个人信息中保存的 AtCoder Cookie（可选）。'}</span></div><button type="button" onClick={onOpenSettings}><Settings size={14} />前往配置</button></div>
        <label className="review-post-option"><input type="checkbox" disabled={busy} checked={includePostContest} onChange={(event) => setIncludePostContest(event.target.checked)} /><i /><span><strong>包含赛后补题</strong><small>{qojVp ? '单独列出 VP 开始后在本场提交页可见的非 VP 记录' : '与正式比赛提交分开标记，不影响比赛过程判断'}</small></span></label>
        <button className="primary review-check" disabled={!canCheck} onClick={() => void inspect()}>{checking ? <LoaderCircle className="spin" size={16} /> : <FileSearch size={16} />}{checking ? '正在检查比赛…' : '检查比赛'}</button>
      </div>

      <div className={`panel review-preview ${preview ? 'ready' : ''}`}>
        {!preview ? <div className="review-empty"><Archive size={30} /><strong>等待检查比赛</strong><span>确认能取得的题目、提交和代码后，再选择保存位置。</span></div> : <>
          <header><div><small lang="en">STEP 2</small><h2>{preview.contestName}</h2><p>{PLATFORM_META[preview.platform].name} · {preview.account} · {preview.contestId}</p></div><div className="review-preview-actions"><button type="button" onClick={() => void api.openExternal(preview.contestUrl)}>打开比赛<ExternalLink size={13} /></button><span className={preview.completeness === 'complete' ? 'complete' : 'partial'}>{preview.completeness === 'complete' ? '数据可用' : '部分可用'}</span></div></header>
          <div className="review-stats"><div><small>题目</small><strong>{preview.problemCount}</strong></div><div><small>提交</small><strong>{preview.submissionCount}</strong></div><div><small>代码</small><strong>{preview.codeAvailable ? '生成时获取' : '不可用'}</strong></div></div>
          {qojVp && preview.startEpoch != null && <p>VP 开始时间（北京时间） {new Date(preview.startEpoch * 1000).toLocaleString('zh-CN', { timeZone: 'Asia/Shanghai', hour12: false })}</p>}
          {preview.notes.length > 0 && <div className="review-notes">{preview.notes.map((note) => <p key={note}><AlertTriangle size={13} />{note}</p>)}</div>}
          <div className="review-package"><strong>固定四文档</strong><span>00-START-HERE · 01-CONTEST · 02-PROBLEMS · 03-SUBMISSIONS</span><small>上传后无需解释；若聊天平台要求输入文字，只需说“开始复盘”。</small></div>
          <button className="primary" disabled={busy} onClick={() => void generate()}>{generating ? <LoaderCircle className="spin" size={16} /> : <Archive size={16} />}{generating ? '正在获取代码并打包…' : '生成复盘包'}</button>
        </>}
      </div>
    </section>
  </>;
}
