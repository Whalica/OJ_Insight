import PageTitle from '../components/HeadingHelp';
import { useEffect, useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import { Download, FileCode2, RefreshCw, Trash2 } from 'lucide-react';
import ContestReviewPage from './ContestReviewPage';
import MarkdownNote from '../components/MarkdownNote';
import ConfirmDialog from '../components/ConfirmDialog';
import PlatformIcon from '../components/PlatformIcon';
import { api } from '../services/api';
import { saveTrainingFile } from '../services/training';
import type { TrainingMatch, VpSubmission } from '../types';
import type { AccountMap } from '../lib/ui';

const verdictName = (value: string) => ({ OK: 'AC', WRONG_ANSWER: 'WA', TIME_LIMIT_EXCEEDED: 'TLE', MEMORY_LIMIT_EXCEEDED: 'MLE', RUNTIME_ERROR: 'RE', COMPILATION_ERROR: 'CE' } as Record<string, string>)[value] || value;

function ReviewCard({ item, notify, reload }: { item: TrainingMatch; notify: (message: string) => void; reload: () => Promise<void> }) {
  const [submissions, setSubmissions] = useState<VpSubmission[]>([]);
  const [codeFiles, setCodeFiles] = useState<[number, string][]>([]);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [codeToRemove, setCodeToRemove] = useState<number | null>(null);
  useEffect(() => { void api.listVpSubmissions(item.id).then(setSubmissions).catch(() => undefined); }, [item.id]);
  useEffect(() => { void api.listVpCodeFiles(item.id).then(setCodeFiles).catch(() => undefined); }, [item.id]);
  const refresh = async () => { try { setSubmissions(await api.refreshVpSubmissions(item.id)); await api.refreshTrainingMatch(item.id); await reload(); notify('提交记录已更新'); } catch (error) { notify(String(error)); } };
  const bind = async (position: number) => { try { const path = await open({ multiple: false, title: '选择本地代码文件' }); if (!path || typeof path !== 'string') return; await api.bindVpCode(item.id, position, path); setCodeFiles(await api.listVpCodeFiles(item.id)); notify('代码已绑定到复盘记录'); } catch (error) { notify(String(error)); } };
  const removeCode = async () => { if (codeToRemove === null) return; try { await api.deleteVpCode(item.id, codeToRemove); setCodeFiles(await api.listVpCodeFiles(item.id)); setCodeToRemove(null); notify('代码绑定已移除'); } catch (error) { notify(String(error)); } };
  const exportPack = async () => { try { const bytes = await api.exportVpReviewPack(item.id); const saved = await saveTrainingFile(`OJ-Insight-VP复盘-${item.id}.zip`, bytes, 'zip'); if (saved) notify(`复盘包已保存到 ${saved.path}`); } catch (error) { notify(String(error)); } };
  const remove = async () => { try { await api.deleteTrainingMatch(item.id); setConfirmDelete(false); await reload(); notify('记录已删除'); } catch (error) { notify(String(error)); } };
  return <article className="panel vp-review-card"><header><div><small>VP · 已结束</small><h2>{item.title}</h2><p>{item.problems.filter((p) => p.solved).length}/{item.problems.length} 题 AC · {new Date((item.endedAt || item.createdAt) * 1000).toLocaleString()}</p></div><div className="icon-actions"><button title="更新可用提交" onClick={() => void refresh()}><RefreshCw size={15} /></button><button title="导出复盘包" onClick={() => void exportPack()}><Download size={15} /></button><button title="删除记录" onClick={() => setConfirmDelete(true)}><Trash2 size={15} /></button></div></header><details><summary>查看题目、提交与笔记</summary><div className="vp-review-body"><h3>整场笔记</h3><MarkdownNote value={item.generalNote} onSave={(text) => api.saveVpNote(item.id, null, text)} placeholder="记录整场总评" />{item.problems.map((entry) => { const rows = submissions.filter((submission) => submission.platform === entry.problem.platform && submission.problemKey === entry.problem.problemKey); const attached = codeFiles.filter(([position]) => position === entry.position); return <section key={entry.position}><h4><PlatformIcon platform={entry.problem.platform} />{entry.position + 1}. {entry.problem.name || entry.problem.problemId} · {entry.solved ? 'AC' : '未 AC'}</h4><div className="vp-review-submissions">{rows.map((submission) => <a href={submission.sourceUrl} target="_blank" rel="noreferrer" key={`${submission.sourceUrl}-${submission.submittedAt}`}>{new Date(submission.submittedAt * 1000).toLocaleTimeString()} · {verdictName(submission.verdict)}</a>)}{rows.length === 0 && <small>暂无可获取的赛时提交；本地同步仅记录 AC。</small>}</div><button className="vp-code-bind" onClick={() => void bind(entry.position)}><FileCode2 size={14} />{attached.length ? '替换本地代码' : '绑定本地代码'}</button>{attached.length > 0 && <span className="vp-attached-code">已绑定：{attached.map(([, name]) => name).join('、')} <button className="danger" onClick={() => setCodeToRemove(entry.position)}>移除绑定</button></span>}<MarkdownNote value={entry.solutionNote} onSave={(text) => api.saveVpNote(item.id, entry.position, text)} placeholder="补充题目思路" /></section>; })}</div></details><footer><button className="primary" onClick={() => void exportPack()}><Download size={15} />导出给大模型的复盘包</button></footer>{confirmDelete && <ConfirmDialog title="删除复盘记录？" message={`将删除“${item.title}”及其笔记和代码绑定，无法撤销。`} onCancel={() => setConfirmDelete(false)} onConfirm={remove} />}{codeToRemove !== null && <ConfirmDialog title="移除代码绑定？" message="将移除此题绑定的本地代码副本，无法撤销。" onCancel={() => setCodeToRemove(null)} onConfirm={removeCode} />}</article>;
}

const REVIEW_HELP = '复盘本地 VP、QOJ 虚拟参赛、AtCoder 和 Codeforces 正式比赛。提交结果以平台可提供的记录为准。';

export default function TrainingReviewPage({ accounts, notify, onOpenSettings, embedded = false }: { accounts: AccountMap; notify: (message: string) => void; onOpenSettings: () => void; embedded?: boolean }) {
  const [matches, setMatches] = useState<TrainingMatch[]>([]);
  const [tab, setTab] = useState<'vp' | 'official' | 'qoj'>('vp');
  const reload = async () => setMatches(await api.listTrainingMatches());
  useEffect(() => { void reload().catch((error) => notify(String(error))); }, [notify]);
  return <>{embedded ? <div className="panel-head review-embedded-head"><div><PageTitle level="h2" title="赛后分析" description={REVIEW_HELP} /></div></div> : <header className="topbar"><div><small lang="en">POST CONTEST</small><PageTitle title="赛后分析" description={REVIEW_HELP} /></div></header>}<div className="review-tabs"><button className={tab === 'vp' ? 'active' : ''} onClick={() => setTab('vp')}>VP 复盘</button><button className={tab === 'official' ? 'active' : ''} onClick={() => setTab('official')}>正式比赛复盘</button><button className={tab === 'qoj' ? 'active' : ''} onClick={() => setTab('qoj')}>QOJ VP 复盘</button></div>{tab === 'vp' ? <div className="vp-review-list">{matches.filter((item) => item.status === 'finished').map((item) => <ReviewCard key={item.id} item={item} notify={notify} reload={reload} />)}{matches.every((item) => item.status !== 'finished') && <div className="panel training-empty">结束一场 VP 后，复盘会出现在这里。</div>}</div> : <ContestReviewPage key={tab} qojVp={tab === 'qoj'} accounts={accounts} notify={notify} onOpenSettings={onOpenSettings} embedded />}</>;
}
