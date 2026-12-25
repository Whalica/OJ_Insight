import PageTitle from '../components/HeadingHelp';
import { useEffect, useMemo, useRef, useState, type CSSProperties, type Dispatch, type SetStateAction } from 'react';
import { createPortal } from 'react-dom';
import { ChevronLeft, ChevronRight, Filter, Github, KeyRound, RefreshCw, Search, X } from 'lucide-react';
import { api } from '../services/api';
import { contestTags, type XcpcContest, type XcpcTier } from '../lib/xcpc';
import KnowledgeRadar from '../components/KnowledgeRadar';
import type { KnowledgeBucket } from '../types';
import { buildKnowledgeProfile } from '../lib/knowledge';

type Series = 'all' | 'ICPC' | 'CCPC' | '省赛' | '其他';
type Progress = 'all' | 'todo' | 'doing' | 'done';

const tierLabels: Record<XcpcTier, string> = { gold: '金牌题', silver: '银牌题', bronze: '铜牌题', iron: '铁牌题' };
const tiers: XcpcTier[] = ['gold', 'silver', 'bronze', 'iron'];
type TrackerHover = {
  context: string;
  label: string;
  title: string;
  detail: string;
  tags: string[];
  left: number;
  top?: number;
  bottom?: number;
  maxHeight: number;
};
type HoverContent = Omit<TrackerHover, 'left' | 'top' | 'bottom' | 'maxHeight'>;

function contestProgress(contest: XcpcContest): Progress {
  const solved = contest.problems.filter((problem) => problem.solved).length;
  return solved === 0 ? 'todo' : contest.problems.length > 0 && solved === contest.problems.length ? 'done' : 'doing';
}

export default function XcpcTrackerPage({ syncing, onSync, onOpenSettings, notify }: { syncing: boolean; onSync: () => Promise<void>; onOpenSettings: () => void; notify: (message: string) => void }) {
  const [contests, setContests] = useState<XcpcContest[]>([]);
  const [catalogLoading, setCatalogLoading] = useState(true);
  const [catalogError, setCatalogError] = useState('');
  const [ratingError, setRatingError] = useState('');
  const [query, setQuery] = useState('');
  const [series, setSeries] = useState<Series>('all');
  const [selectedStages, setSelectedStages] = useState<string[]>([]);
  const [selectedYears, setSelectedYears] = useState<string[]>([]);
  const [selectedSites, setSelectedSites] = useState<string[]>([]);
  const [selectedProgress, setSelectedProgress] = useState<Progress[]>([]);
  const [selectedTiers, setSelectedTiers] = useState<XcpcTier[]>([]);
  const [showDifficulty, setShowDifficulty] = useState(() => localStorage.getItem('oj-insight.xcpc.show-difficulty') !== 'false');
  const [showProblemNames, setShowProblemNames] = useState(() => localStorage.getItem('oj-insight.xcpc.show-problem-names') === 'true');
  const [showTags, setShowTags] = useState(() => localStorage.getItem('oj-insight.xcpc.show-tags') === 'true');
  const [shortContestNames, setShortContestNames] = useState(() => localStorage.getItem('oj-insight.xcpc.short-contest-names') === 'true');
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [trackerHover, setTrackerHover] = useState<TrackerHover | null>(null);
  const [page, setPage] = useState(1);
  const filterRef = useRef<HTMLDivElement>(null);
  const tooltipRef = useRef<HTMLDivElement>(null);
  const tooltipCloseTimer = useRef<number | null>(null);
  const catalogRequest = useRef(0);
  const pageSize = 15;

  const loadCatalog = async (forceRefresh = false, refreshRatings = false) => {
    const request = ++catalogRequest.current;
    setCatalogLoading(true); setCatalogError(''); setRatingError('');
    try {
      const items = await api.getXcpcContests(forceRefresh, refreshRatings);
      if (request !== catalogRequest.current) return;
      setContests(items);
      // QOJ's catalog has no tiers. Show cached problems first, then fetch the
      // public standings when ratings are absent or an old match was invalidated.
      if (!refreshRatings && (items.some((contest) => contest.ratingsStale) ||
          (items.some((contest) => contest.problems.length > 0) &&
           !items.some((contest) => contest.problems.some((problem) => problem.tier))))) {
        try {
          const rated = await api.getXcpcContests(false, true);
          if (request === catalogRequest.current) setContests(rated);
        } catch (error) {
          if (request === catalogRequest.current) setRatingError(String(error));
        }
      }
    } catch (error) { if (request === catalogRequest.current) setCatalogError(String(error)); }
    finally { if (request === catalogRequest.current) setCatalogLoading(false); }
  };

  useEffect(() => { void loadCatalog(); return () => { catalogRequest.current += 1; }; }, []);

  useEffect(() => {
    const close = (event: MouseEvent) => { if (!filterRef.current?.contains(event.target as Node)) setFiltersOpen(false); };
    const escape = (event: KeyboardEvent) => { if (event.key === 'Escape') setFiltersOpen(false); };
    document.addEventListener('mousedown', close); document.addEventListener('keydown', escape);
    return () => { document.removeEventListener('mousedown', close); document.removeEventListener('keydown', escape); };
  }, []);

  useEffect(() => {
    if (!trackerHover) return;
    const close = () => setTrackerHover(null);
    const closeOnScroll = (event: Event) => { if (!tooltipRef.current?.contains(event.target as Node)) close(); };
    const escape = (event: KeyboardEvent) => { if (event.key === 'Escape') close(); };
    window.addEventListener('resize', close);
    document.addEventListener('scroll', closeOnScroll, true);
    document.addEventListener('keydown', escape);
    return () => {
      window.removeEventListener('resize', close);
      document.removeEventListener('scroll', closeOnScroll, true);
      document.removeEventListener('keydown', escape);
    };
  }, [trackerHover]);

  useEffect(() => {
    const card = tooltipRef.current;
    if (!trackerHover || !card) return;
    const scrollPage = (event: WheelEvent) => {
      if (event.ctrlKey) return;
      event.preventDefault();
      const scale = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? window.innerHeight : 1;
      window.scrollBy(event.deltaX * scale, event.deltaY * scale);
    };
    card.addEventListener('wheel', scrollPage, { passive: false });
    return () => card.removeEventListener('wheel', scrollPage);
  }, [trackerHover]);

  useEffect(() => () => { if (tooltipCloseTimer.current != null) window.clearTimeout(tooltipCloseTimer.current); }, []);

  const filtered = useMemo(() => {
    const keyword = query.trim().toLowerCase();
    return contests.filter((contest) => {
      const haystack = keyword && `${contest.name} ${contest.shortName} ${contest.site} ${contest.year}`.toLowerCase();
      return (!keyword || haystack.includes(keyword)) &&
        (series === 'all' || contest.series.includes(series)) &&
        (!selectedStages.length || selectedStages.includes(contest.stage)) &&
        (!selectedYears.length || selectedYears.includes(contest.year)) &&
        (!selectedSites.length || selectedSites.includes(contest.site)) &&
        (!selectedProgress.length || selectedProgress.includes(contestProgress(contest))) &&
        (!selectedTiers.length || contest.problems.some((problem) => problem.tier && selectedTiers.includes(problem.tier)));
    });
  }, [contests, query, selectedProgress, selectedSites, selectedStages, selectedTiers, selectedYears, series]);

  const years = useMemo(() => [...new Set(contests.map((contest) => contest.year))].sort((a, b) => b.localeCompare(a)), [contests]);
  const sites = useMemo(() => [...new Set(contests.map((contest) => contest.site))].sort((a, b) => a.localeCompare(b, 'zh-CN')), [contests]);
  const stages = useMemo(() => [...new Set(contests.map((contest) => contest.stage))], [contests]);
  const displayedProblems = (contest: XcpcContest) => selectedTiers.length
    ? contest.problems.filter((problem) => problem.tier && selectedTiers.includes(problem.tier))
    : contest.problems;

  const pageCount = Math.max(1, Math.ceil(filtered.length / pageSize));
  const visible = filtered.slice((Math.min(page, pageCount) - 1) * pageSize, Math.min(page, pageCount) * pageSize);
  const widestVisibleContest = Math.max(1, ...visible.map((contest) => displayedProblems(contest).length));
  const { solvedContests, solvedProblems, totalProblems, ratedContests } = useMemo(() => {
    const totals = { solvedContests: 0, solvedProblems: 0, totalProblems: 0, ratedContests: 0 };
    for (const contest of filtered) {
      if (contest.boardSource) totals.ratedContests++;
      let total = 0;
      let solved = 0;
      for (const problem of contest.problems) {
        if (selectedTiers.length && (!problem.tier || !selectedTiers.includes(problem.tier))) continue;
        total++;
        if (problem.solved) solved++;
      }
      totals.totalProblems += total;
      totals.solvedProblems += solved;
      if (total && solved === total) totals.solvedContests++;
    }
    return totals;
  }, [filtered, selectedTiers]);
  const knowledge = useMemo<KnowledgeBucket[]>(() => buildKnowledgeProfile('qoj', contests.flatMap((contest) => contest.problems)), [contests]);
  const activeFilterCount = [selectedStages, selectedYears, selectedSites, selectedProgress, selectedTiers].filter((values) => values.length > 0).length;

  const updatePreference = (key: string, value: boolean, setter: (value: boolean) => void) => {
    localStorage.setItem(key, String(value)); setter(value);
  };
  const clearFilters = () => { setSelectedStages([]); setSelectedYears([]); setSelectedSites([]); setSelectedProgress([]); setSelectedTiers([]); setPage(1); };
  const toggleFilter = <T extends string>(value: T, setter: Dispatch<SetStateAction<T[]>>) => {
    setter((current) => current.includes(value) ? current.filter((item) => item !== value) : [...current, value]);
    setPage(1);
  };
  const updateCatalog = async () => {
    const request = ++catalogRequest.current;
    const before = contests.filter((contest) => contest.boardSource).length;
    setCatalogLoading(true); setCatalogError(''); setRatingError('');
    try {
      const next = await api.getXcpcContests(true, true);
      if (request !== catalogRequest.current) return;
      setContests(next);
      const after = next.filter((contest) => contest.boardSource).length;
      notify(`赛事数据更新完成：${next.length} 场，榜单覆盖 ${after} 场${after > before ? `（新增 ${after - before} 场）` : ''}`);
    } catch (error) { if (request === catalogRequest.current) { setCatalogError(String(error)); notify(`赛事数据更新失败：${String(error)}`); } }
    finally { if (request === catalogRequest.current) setCatalogLoading(false); }
  };

  const showTrackerHover = (button: HTMLButtonElement, content: HoverContent) => {
    if (tooltipCloseTimer.current != null) window.clearTimeout(tooltipCloseTimer.current);
    const rect = button.getBoundingClientRect();
    const below = window.innerHeight - rect.bottom;
    const above = rect.top;
    const placeAbove = below < 220 && above > below;
    setTrackerHover({
      ...content,
      left: Math.max(12, Math.min(rect.left + rect.width / 2 - 160, window.innerWidth - 332)),
      top: placeAbove ? undefined : rect.bottom + 8,
      bottom: placeAbove ? window.innerHeight - rect.top + 8 : undefined,
      maxHeight: Math.max(80, Math.min(340, (placeAbove ? above : below) - 20)),
    });
  };
  const scheduleTrackerHoverClose = () => {
    if (tooltipCloseTimer.current != null) window.clearTimeout(tooltipCloseTimer.current);
    tooltipCloseTimer.current = window.setTimeout(() => setTrackerHover(null), 120);
  };

  return <>
    <header className="topbar xcpc-topbar">
      <div><small lang="en">ICPC / CCPC · CONTEST TRACKER</small><PageTitle title="ICPC / CCPC Tracker" description="浏览 ICPC、CCPC 与省赛题集，追踪 QOJ 补题进度。" lang="en" /><button className="xcpc-action xcpc-tag-source" title="题目标签数据整理自 xcpcrating，点击打开 GitHub 仓库" onClick={() => void api.openExternal('https://github.com/Hei-MaoM/xcpcrating')}><Github size={13} />ICPC/CCPC 题目标签来源：xcpcrating</button></div>
      <div className="xcpc-top-actions">
        <button className="xcpc-action credential-help" onClick={onOpenSettings}><KeyRound size={13} />配置 QOJ Cookie</button>
        <button className="xcpc-action" disabled={catalogLoading} onClick={() => void updateCatalog()}><RefreshCw className={catalogLoading ? 'spin' : ''} size={13} />{catalogLoading ? '更新赛事数据中' : '更新赛事数据'}</button>
        <button className="xcpc-action primary" disabled={syncing} onClick={async () => { await onSync(); await loadCatalog(); }}><RefreshCw className={syncing ? 'spin' : ''} size={13} />{syncing ? '同步中' : '同步 QOJ'}</button>
      </div>
    </header>

    <section className="xcpc-summary" aria-label="ICPC/CCPC 统计">
      <div><span>收录比赛</span><strong>{filtered.length} 场</strong><small>当前筛选</small></div>
      <div><span>完成比赛</span><strong>{solvedContests} 场</strong><small>全部题目 AC</small></div>
      <div><span>完成题目</span><strong>{solvedProblems} / {totalProblems}</strong><small>按比赛题目统计</small></div>
      <div><span>榜单覆盖</span><strong>{ratedContests} / {filtered.length}</strong><small>有公开榜单评级</small></div>
    </section>
    <div className="icpc-knowledge"><KnowledgeRadar data={knowledge} selectedPlatform="qoj" /></div>

    <section className="xcpc-search-row" ref={filterRef}>
      <label className="xcpc-search"><Search size={15} /><input aria-label="搜索比赛" value={query} onChange={(event) => { setQuery(event.target.value); setPage(1); }} placeholder="搜索比赛名称、简称、城市或年份…" />{query && <button aria-label="清除搜索" onClick={() => setQuery('')}><X size={13} /></button>}</label>
      <button className={`xcpc-filter-trigger ${filtersOpen ? 'active' : ''}`} aria-expanded={filtersOpen} onClick={() => setFiltersOpen((value) => !value)}><Filter size={14} />筛选{activeFilterCount > 0 && <b>{activeFilterCount}</b>}</button>
      {filtersOpen && <div className="xcpc-filter-popover">
        <header><strong>筛选条件</strong><span>选择后即时更新</span></header>
        <div className="xcpc-filter-grid">
          <FilterGroup label="阶段" values={stages} selected={selectedStages} onToggle={(value) => toggleFilter(value, setSelectedStages)} onClear={() => { setSelectedStages([]); setPage(1); }} />
          <FilterGroup label="年份" values={years} selected={selectedYears} onToggle={(value) => toggleFilter(value, setSelectedYears)} onClear={() => { setSelectedYears([]); setPage(1); }} />
          <FilterGroup label="省份 / 赛站" values={sites} selected={selectedSites} onToggle={(value) => toggleFilter(value, setSelectedSites)} onClear={() => { setSelectedSites([]); setPage(1); }} />
          <FilterGroup label="进度" values={['todo', 'doing', 'done'] as Progress[]} labels={{ todo: '未开始', doing: '进行中', done: '已完成' }} selected={selectedProgress} onToggle={(value) => toggleFilter(value, setSelectedProgress)} onClear={() => { setSelectedProgress([]); setPage(1); }} />
          <FilterGroup label="题目颜色" values={tiers} labels={tierLabels} selected={selectedTiers} optionClassName={(value) => `tier-${value}`} onToggle={(value) => toggleFilter(value, setSelectedTiers)} onClear={() => { setSelectedTiers([]); setPage(1); }} />
        </div>
        <footer><button onClick={clearFilters}>清除筛选</button></footer>
      </div>}
    </section>

    <section className={`panel xcpc-panel ${showProblemNames ? 'show-problem-names' : 'compact-problems'} ${showDifficulty ? '' : 'hide-difficulty'}`} style={{ '--xcpc-problems-width': `${widestVisibleContest * 128}px` } as CSSProperties}>
      <div className="xcpc-toolbar">
        <div className="source-segments">{(['all', 'ICPC', 'CCPC', '省赛', '其他'] as Series[]).map((value) => <button key={value} className={series === value ? 'active' : ''} onClick={() => { setSeries(value); setPage(1); }}>{value === 'all' ? '全部' : value}</button>)}</div>
        <div className="xcpc-view-options">
          <span>共 <strong>{filtered.length}</strong> 场 · 时间倒序</span>
          <button type="button" role="switch" aria-checked={showProblemNames} onClick={() => updatePreference('oj-insight.xcpc.show-problem-names', !showProblemNames, setShowProblemNames)}><i aria-hidden="true" />题目名称</button>
          <button type="button" role="switch" aria-checked={showDifficulty} onClick={() => updatePreference('oj-insight.xcpc.show-difficulty', !showDifficulty, setShowDifficulty)}><i aria-hidden="true" />难度颜色</button>
          <button type="button" role="switch" aria-checked={showTags} onClick={() => updatePreference('oj-insight.xcpc.show-tags', !showTags, setShowTags)}><i aria-hidden="true" />知识标签</button>
          <div className="source-segments xcpc-name-mode"><button className={!shortContestNames ? 'active' : ''} onClick={() => updatePreference('oj-insight.xcpc.short-contest-names', false, setShortContestNames)}>全称</button><button className={shortContestNames ? 'active' : ''} onClick={() => updatePreference('oj-insight.xcpc.short-contest-names', true, setShortContestNames)}>简称</button></div>
        </div>
      </div>

      <div className="xcpc-table-scroll">
        {catalogLoading && !contests.length && <div className="empty">正在从 QOJ 载入赛事目录…</div>}
        {catalogError && <div className="empty">赛事数据载入失败：{catalogError} <button onClick={() => void updateCatalog()}>重试</button></div>}
        {ratingError && <div className="empty" role="status">难度评级更新失败，已保留题目列表：{ratingError} <button disabled={catalogLoading} onClick={() => void loadCatalog()}>重试评级</button></div>}
        {!catalogLoading && !ratingError && contests.some((contest) => contest.ratingsStale) && <div className="empty" role="status">部分比赛暂无可靠的榜单统计，可稍后点击“更新赛事数据”重试。</div>}
        {!catalogLoading && !ratingError && !contests.some((contest) => contest.ratingsStale) && contests.some((contest) => contest.problems.length > 0) && !contests.some((contest) => contest.problems.some((problem) => problem.tier)) && <div className="empty" role="status">暂未匹配到公开榜单，题目显示为未评级；可稍后点击“更新赛事数据”重试。</div>}
        {!catalogLoading && contests.length > 0 && !contests.some((contest) => contest.problems.length > 0) && <div className="empty">QOJ 当前只返回了比赛索引，没有返回题目链接。请在设置中填写 完整 QOJ Cookie（cookie_name=cookie_value） 后重新更新目录。</div>}
        <table className="xcpc-table">
          <thead><tr><th className="xcpc-contest-column">比赛</th><th className="xcpc-date-column">日期</th><th className="xcpc-progress-column">进度</th><th className="xcpc-problems-column">题目</th></tr></thead>
          <tbody>{visible.map((contest) => {
            const problems = displayedProblems(contest);
            const solved = problems.filter((problem) => problem.solved).length;
            const percentage = problems.length ? Math.round(solved / problems.length * 100) : 0;
            const contestHover: HoverContent = {
              context: 'ICPC / CCPC Tracker', label: '', title: contest.name,
              detail: [contest.date, contest.site].filter(Boolean).join(' · '), tags: [],
            };
            return <tr key={contest.id} className={problems.length > 0 && solved === problems.length ? 'complete' : ''}>
              <td className="xcpc-contest-column"><button aria-label={contest.name}
                onMouseEnter={(event) => showTrackerHover(event.currentTarget, contestHover)} onMouseLeave={scheduleTrackerHoverClose}
                onFocus={(event) => showTrackerHover(event.currentTarget, contestHover)} onBlur={() => setTrackerHover(null)}
                onClick={() => { setTrackerHover(null); void api.openExternal(contest.url); }}>{shortContestNames ? contest.shortName : contest.name}</button><div>{contestTags(contest).map(({ label, className }) => <span className={className} key={label}>{label}</span>)}</div></td>
              <td className="xcpc-date-column"><strong>{contest.date ? contest.date.slice(5) : '—'}</strong><small>{contest.year}</small></td>
              <td className="xcpc-progress-column"><strong>{solved} / {problems.length}</strong><i><b style={{ width: `${percentage}%` }} /></i></td>
              <td className="xcpc-problems-cell"><div className="xcpc-problem-list">{problems.map((problem) => {
                const rating = showDifficulty ? ` · ${problem.tier ? tierLabels[problem.tier] : '未评级'}` : '';
                const accepted = problem.acceptedTeams == null ? '' : ` · ${problem.acceptedTeams}${problem.totalTeams == null ? '' : `/${problem.totalTeams}`} 队通过`;
                const knowledge = [...(problem.tagAxes || []), ...(problem.tags || [])].filter((value, index, values) => value && values.indexOf(value) === index);
                const tagText = showTags && knowledge.length ? ` · 标签：${knowledge.join(' / ')}` : '';
                const displayName = problem.name || '题目';
                const problemHover: HoverContent = {
                  context: contest.shortName, label: showDifficulty ? (problem.tier ? tierLabels[problem.tier] : '未评级') : '',
                  title: `${problem.index}. ${displayName}`,
                  detail: problem.acceptedTeams == null ? '暂无通过队数' : `${problem.acceptedTeams}${problem.totalTeams == null ? '' : ` / ${problem.totalTeams}`} 队通过`,
                  tags: showTags ? knowledge : [],
                };
                return <div key={`${problem.index}-${problem.problemId}`} className={`xcpc-problem ${problem.solved ? 'solved' : ''} ${problem.tier ? `tier-${problem.tier}` : 'tier-unrated'}`}>
                  <button aria-label={`${problem.index}. ${displayName}${rating}${accepted}${tagText}`}
                    onMouseEnter={(event) => showTrackerHover(event.currentTarget, problemHover)}
                    onMouseLeave={scheduleTrackerHoverClose}
                    onFocus={(event) => showTrackerHover(event.currentTarget, problemHover)}
                    onBlur={() => setTrackerHover(null)}
                    onClick={() => { setTrackerHover(null); void api.openExternal(problem.url); }}>
                    <strong>{showProblemNames ? `${problem.index}. ${displayName}` : problem.index}</strong>
                    {showProblemNames && showTags && knowledge.length > 0 && <small className="xcpc-problem-tags">{knowledge.slice(0, 2).map((tag) => <i key={tag}>{tag}</i>)}</small>}
                    {showProblemNames && <small className="xcpc-problem-accepted">{problem.acceptedTeams == null ? `QOJ #${problem.problemId}` : `${problem.acceptedTeams}${problem.totalTeams == null ? '' : ` / ${problem.totalTeams}`} 队通过`}</small>}
                  </button>
                </div>;
              })}{problems.length === 0 && <span className="xcpc-no-problems">暂无题目</span>}</div></td>
            </tr>;
          })}</tbody>
        </table>
        {!visible.length && <div className="empty">没有符合当前条件的比赛。</div>}
      </div>

      <footer className="xcpc-footer"><div className="xcpc-legend"><span className="gold"><i />金 ≤10%</span><span className="silver"><i />银 ≤30%</span><span className="bronze"><i />铜 ≤60%</span><span className="iron"><i />铁 &gt;60%</span><em /><span className="solved"><i />已 AC</span></div><div className="xcpc-pagination"><label>第 <select aria-label="跳转页码" value={Math.min(page, pageCount)} onChange={(event) => setPage(Number(event.target.value))}>{Array.from({ length: pageCount }, (_, index) => <option value={index + 1} key={index + 1}>{index + 1}</option>)}</select> / {pageCount} 页</label><button disabled={page <= 1} onClick={() => setPage((value) => Math.max(1, value - 1))}><ChevronLeft size={14} /></button><button disabled={page >= pageCount} onClick={() => setPage((value) => Math.min(pageCount, value + 1))}><ChevronRight size={14} /></button></div></footer>
    </section>
    {trackerHover && createPortal(<div ref={tooltipRef} className="xcpc-hover-card" role="tooltip" onMouseEnter={() => { if (tooltipCloseTimer.current != null) window.clearTimeout(tooltipCloseTimer.current); }} onMouseLeave={scheduleTrackerHoverClose} style={{ left: trackerHover.left, top: trackerHover.top, bottom: trackerHover.bottom, maxHeight: trackerHover.maxHeight }}>
      <div className="xcpc-hover-card-head"><span>{trackerHover.context}</span>{trackerHover.label && <span>{trackerHover.label}</span>}</div>
      <strong>{trackerHover.title}</strong>
      {trackerHover.detail && <p>{trackerHover.detail}</p>}
      {trackerHover.tags.length > 0 && <div className="xcpc-hover-card-tags">{trackerHover.tags.map((tag) => <span key={tag}>{tag}</span>)}</div>}
    </div>, document.body)}
  </>;
}

function FilterGroup<T extends string>({ label, values, labels, selected, optionClassName, onToggle, onClear }: { label: string; values: T[]; labels?: Partial<Record<T, string>>; selected: T[]; optionClassName?: (value: T) => string; onToggle: (value: T) => void; onClear: () => void }) {
  return <fieldset className="xcpc-filter-group"><legend><span>{label}{selected.length > 0 && <b>{selected.length}</b>}</span><button type="button" disabled={!selected.length} onClick={onClear}>清空</button></legend><div>{values.map((value) => <label key={value} className={optionClassName?.(value)}><input type="checkbox" checked={selected.includes(value)} onChange={() => onToggle(value)} /><i />{labels?.[value] || value}</label>)}</div></fieldset>;
}
