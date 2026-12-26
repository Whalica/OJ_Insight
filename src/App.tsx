import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Download, Maximize2, Minus, X } from 'lucide-react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import Sidebar from './components/Sidebar';
import DayDrawer from './components/DayDrawer';
import DifficultyDrawer from './components/DifficultyDrawer';
import RelationshipNotice from './components/RelationshipNotice';
import StudyAssistant from './components/StudyAssistant';
import OnboardingWizard from './components/OnboardingWizard';
import DashboardPage from './pages/DashboardPage';
import ProblemSetsHubPage from './pages/ProblemSetsHubPage';
import ContestsHubPage from './pages/ContestsHubPage';
import AboutPage from './pages/AboutPage';
import ExportPage from './pages/ExportPage';
import SettingsPage from './pages/SettingsPage';
import RelationshipsPage from './pages/RelationshipsPage';
import XcpcTrackerPage from './pages/XcpcTrackerPage';
import FavoritesPage from './pages/FavoritesPage';
import TrainingPage from './pages/TrainingPage';
import SolveJournalPage from './pages/SolveJournalPage';
import ExternalTrackerPage, { type ExternalTracker } from './pages/ExternalTrackerPage';
import { api } from './services/api';
import { JOURNAL_CHANGED, newSolveRecord, saveSolveRecord, selectSolveDraft } from './services/solveJournal';
import { initialTimeZone, millisecondsUntilNextDay, today } from './lib/date';
import type { Page } from './lib/navigation';
import { PLATFORM_ORDER } from './lib/platforms';
import { initialMetric, initialScope, recentHalfYearRange, scopeRange, type TimeScope } from './lib/ui';
import { applyPreferences, loadPreferences, savePreferences, type Preferences } from './lib/preferences';
import { LocaleProvider, resolveLocale } from './lib/i18n';
import { useAccounts } from './hooks/useAccounts';
import { useFollowing } from './hooks/useFollowing';
import { useSnapshot } from './hooks/useSnapshot';
import { useSync } from './hooks/useSync';
import { useUpdater } from './hooks/useUpdater';
import type { Metric, Platform, ProblemSetProblem } from './types';

export default function App() {
  const [preferences, setPreferences] = useState<Preferences>(loadPreferences);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(() => localStorage.getItem('oj-insight.sidebar-collapsed') === 'true');
  const [updateNoticeMinimized, setUpdateNoticeMinimized] = useState(false);
  const [page, setPage] = useState<Page>(() => {
    const saved = loadPreferences();
    const last = localStorage.getItem('oj-insight.last-page') as Page | null;
    const valid = ['overview', 'xcpc', 'tracker-codeforces', 'tracker-atcoder', 'contest-review', 'problem-sets', 'community', 'favorites', 'contests', 'vp', 'training', 'solve-journal', 'relationships', 'export', 'settings', 'about'].includes(last || '');
    // Platform pages are gone: an old saved platform page becomes the dashboard platform filter.
    return saved.startupPage === 'last' && last && valid ? last : 'overview';
  });
  const [selectedPlatform, setSelectedPlatform] = useState<Platform | null>(() => {
    const saved = localStorage.getItem('oj-insight.selected-platform');
    if (PLATFORM_ORDER.includes(saved as Platform)) return saved as Platform;
    const last = localStorage.getItem('oj-insight.last-page');
    return PLATFORM_ORDER.includes(last as Platform) ? last as Platform : null;
  });
  const embeddedTracker = page.startsWith('tracker-') ? page.slice('tracker-'.length) as ExternalTracker : null;
  const [mountedTracker, setMountedTracker] = useState<ExternalTracker | null>(embeddedTracker);
  const [timeZone, setTimeZoneState] = useState(initialTimeZone);
  const [timeScope, setTimeScopeState] = useState<TimeScope>(() => initialScope(timeZone));
  const [metric, setMetricState] = useState<Metric>(initialMetric);
  const [accountFilter, setAccountFilter] = useState('');
  const [sourceFilter, setSourceFilter] = useState('');
  const [selectedDay, setSelectedDay] = useState(() => today(timeZone));
  const [toast, setToast] = useState('');
  const [assistantVisible, setAssistantVisible] = useState(() => localStorage.getItem('oj-insight.study-assistant.visible') === 'true');
  const [assistantExpanded, setAssistantExpanded] = useState(false);
  useEffect(() => {
    if (isTauri() && assistantVisible) void invoke('open_study_assistant').catch((error) => notify(String(error)));
  }, []);
  useEffect(() => {
    const update = (event: StorageEvent) => {
      if (event.key === 'oj-insight.study-assistant.visible') setAssistantVisible(event.newValue === 'true');
    };
    window.addEventListener('storage', update);
    return () => window.removeEventListener('storage', update);
  }, []);

  const range = useMemo(() => selectedPlatform === 'luogu' ? recentHalfYearRange(timeZone) : scopeRange(timeScope, timeZone), [selectedPlatform, timeScope, selectedDay, timeZone]);
  const switchPlatform = useCallback((platform: Platform | null) => {
    setSelectedPlatform(platform);
    localStorage.setItem('oj-insight.selected-platform', platform || '');
    // The platform filter only renders on the dashboard, so switching it from the
    // sidebar has to bring the dashboard into view.
    setPage('overview');
  }, []);
  const setTimeScope = (value: TimeScope) => { localStorage.setItem('oj-insight.time-scope', String(value)); setTimeScopeState(value); };
  const setMetric = (value: Metric) => { localStorage.setItem('oj-insight.metric', value); setMetricState(value); };
  const setTimeZone = (value: string) => { localStorage.setItem('oj-insight.time-zone', value); setTimeZoneState(value); setSelectedDay(today(value)); };
  const updatePreferences = (patch: Partial<Preferences>) => setPreferences((current) => {
    const next = { ...current, ...patch };
    savePreferences(next);
    return next;
  });
  const notify = useCallback((message: string) => {
    setToast(message);
    window.setTimeout(() => setToast(''), 3600);
  }, []);
  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void listen<{ id: string; title: string; created: boolean }>('companion-draft-received', (event) => {
      window.dispatchEvent(new Event(JOURNAL_CHANGED));
      notify(event.payload.created ? `已从 Competitive Companion 创建草稿：${event.payload.title}` : `已保留这道题的现有草稿：${event.payload.title}`);
    }).then((stop) => { if (active) unlisten = stop; else stop(); }).catch((error) => notify(`小助手联动事件监听失败：${error}`));
    return () => { active = false; unlisten?.(); };
  }, [notify]);
  const { accounts, statuses, accountsLoaded, loadAccounts, loadStatuses } = useAccounts();
  const [openAccounts, setOpenAccounts] = useState(false);
  const configureAccounts = () => { setOpenAccounts(true); setPage('settings'); };
  useEffect(() => { if (page !== 'settings') setOpenAccounts(false); }, [page]);
  const [onboardingStep, setOnboardingStep] = useState<number | null>(null);
  const {
    snapshot, solvedGains, loading,
    dayDetail, dayLoading, difficultyDetail, difficultyLoading,
    loadSnapshot, openDay, closeDay, openDifficulty, closeDifficulty,
  } = useSnapshot({ selectedPlatform, range, metric, accountFilter, sourceFilter, timeZone, notify });
  const { syncing, syncTip, syncProgress, syncOne, syncAll } = useSync({
    accounts,
    accountsLoaded,
    autoSync: preferences.autoSync,
    loadSnapshot,
    loadStatuses,
    notify,
  });
  const {
    watchedPeople, watchedEvents, watchedNotifications, watchedSyncing, autoWatch,
    syncWatched, saveWatched, editWatched, deleteWatched, dismissWatched, setAutoWatch,
  } = useFollowing({
    retention: preferences.watchedEventRetention,
    autoSync: preferences.autoSync,
    syncing,
    notify,
  });
  const {
    availableUpdate,
    installingUpdate,
    updateProgress,
    updateStage,
    checkUpdate,
    cancelUpdate,
    dismissUpdate,
    skipUpdate,
    installUpdate,
    openRelease,
  } = useUpdater({ preferences, syncing, notify, updatePreferences });

  useEffect(() => {
    let timer = 0;
    const schedule = () => {
      timer = window.setTimeout(() => { setSelectedDay(today(timeZone)); schedule(); }, millisecondsUntilNextDay(timeZone));
    };
    schedule(); return () => window.clearTimeout(timer);
  }, [timeZone]);

  useEffect(() => {
    const media = window.matchMedia('(prefers-color-scheme: dark)');
    const apply = () => applyPreferences(preferences, media.matches);
    apply();
    media.addEventListener('change', apply);
    return () => media.removeEventListener('change', apply);
  }, [preferences]);

  const xcpcKnowledgeLoaded = useRef(false);
  useEffect(() => {
    Promise.all([loadAccounts(), loadStatuses()]).catch((error) => notify(String(error)));
  }, [loadAccounts, loadStatuses, notify]);
  useEffect(() => {
    if (!accountsLoaded || xcpcKnowledgeLoaded.current || !accounts.qoj.some((entry) => entry.account.trim())) return;
    xcpcKnowledgeLoaded.current = true;
    api.getXcpcContests(false, false).then(() => loadSnapshot()).catch(() => undefined);
  }, [accountsLoaded, accounts.qoj, loadSnapshot]);
  useEffect(() => { setAccountFilter(''); setSourceFilter(''); }, [selectedPlatform]);
  // Switching the dashboard platform used to be a page change, which scrolled back to the top.
  useEffect(() => { window.scrollTo({ top: 0, behavior: 'auto' }); }, [selectedPlatform]);
  useEffect(() => { if (selectedPlatform === 'luogu' && metric !== 'activity') setMetric('activity'); }, [selectedPlatform, metric]);
  useEffect(() => {
    closeDay(); closeDifficulty(); window.scrollTo({ top: 0, behavior: 'auto' }); localStorage.setItem('oj-insight.last-page', page);
    if (embeddedTracker) setMountedTracker(embeddedTracker);
  }, [page, embeddedTracker]);
  const toggleSidebar = () => setSidebarCollapsed((current) => {
    localStorage.setItem('oj-insight.sidebar-collapsed', String(!current));
    return !current;
  });
  const openAssistant = () => {
    if (isTauri()) {
      void invoke('open_study_assistant').then(() => {
        localStorage.setItem('oj-insight.study-assistant.visible', 'true');
        setAssistantVisible(true);
      }).catch((error) => notify(`打开小助手失败：${error}`));
      return;
    }
    if (assistantVisible) setAssistantExpanded(true);
    else {
      localStorage.setItem('oj-insight.study-assistant.visible', 'true');
      setAssistantVisible(true);
      setAssistantExpanded(false);
    }
  };
  const closeAssistant = () => {
    localStorage.setItem('oj-insight.study-assistant.visible', 'false');
    setAssistantVisible(false);
    setAssistantExpanded(false);
  };
  const solveFromSet = async (problem: ProblemSetProblem['problem']) => {
    try {
      const record = { ...newSolveRecord(), title: problem.name || problem.problemId || problem.problemKey, url: problem.url, platform: problem.platform };
      await saveSolveRecord(record);
      selectSolveDraft(record.id);
      openAssistant();
    } catch (error) { notify(`启动小助手失败：${error}`); }
  };
  return <LocaleProvider locale={resolveLocale(preferences.language)}><div className={`app-shell ${sidebarCollapsed ? 'sidebar-collapsed' : ''}`}>
    <Sidebar page={page} onChange={setPage} collapsed={sidebarCollapsed} onToggle={toggleSidebar} onAssistant={openAssistant} assistantVisible={assistantVisible} selectedPlatform={selectedPlatform} onPlatform={switchPlatform} />
    <main className={`main ${page.startsWith('tracker-') ? 'main-tracker' : ''}`}>
      {page === 'training' ? <TrainingPage notify={notify} onOpenProblemSets={() => setPage('problem-sets')} onOpenContests={() => setPage('contests')} /> :
       page === 'solve-journal' ? <SolveJournalPage notify={notify} onOpenAssistant={openAssistant} /> :
       page === 'problem-sets' || page === 'community' ? <ProblemSetsHubPage key={page} initialTab={page === 'community' ? 'community' : 'local'} notify={notify} onSolveProblem={(problem) => void solveFromSet(problem)} onTrain={(setId) => { void api.contestFromSet(setId, 'balanced', 120).then((contest) => { notify(`已从题单创建比赛“${contest.title}”`); setPage('contests'); }).catch((error) => notify(String(error))); }} /> :
       page === 'favorites' ? <FavoritesPage notify={notify} /> :
       page === 'contests' || page === 'vp' || page === 'contest-review' ? <ContestsHubPage onOpenVp={() => setPage('vp')} key={page} initialTab={page === 'vp' ? 'vp' : page === 'contest-review' ? 'review' : 'library'} notify={notify} accounts={accounts} onOpenSettings={configureAccounts} /> :
       page === 'settings' ? <SettingsPage openAccounts={openAccounts} onOpenOnboarding={() => setOnboardingStep(0)} syncing={syncing} notify={notify} accounts={accounts} timeZone={timeZone} onTimeZone={setTimeZone} preferences={preferences} onPreferences={updatePreferences} statuses={statuses} onSync={syncOne} onSyncAll={syncAll} onCleared={async () => { closeDay(); await Promise.all([loadSnapshot(), loadStatuses()]); }} onSaved={async () => { closeDay(); setAccountFilter(''); setSourceFilter(''); await Promise.all([loadAccounts(), loadSnapshot(), loadStatuses()]); notify('账号已保存，移除 ID 的本地记录已清理'); }} /> :
      page === 'relationships' ? <RelationshipsPage people={watchedPeople} events={watchedEvents.slice(0, preferences.watchedEventRetention)} timeZone={timeZone} syncing={watchedSyncing || !!syncing} autoCheck={autoWatch} onAutoCheck={setAutoWatch} onSync={() => syncWatched()} onSyncPerson={(personId) => syncWatched(personId)} onSave={saveWatched} onEdit={editWatched} onDelete={deleteWatched} onDismiss={dismissWatched} notify={notify} /> :
       page === 'export' ? <ExportPage accounts={accounts} metric={metric} timeZone={timeZone} /> :
       page === 'about' ? <AboutPage syncing={syncing} availableUpdate={availableUpdate} installingUpdate={installingUpdate} updateProgress={updateProgress} updateStage={updateStage} checkUpdate={checkUpdate} installUpdate={installUpdate} cancelUpdate={cancelUpdate} /> :
       page === 'xcpc' ? <XcpcTrackerPage syncing={syncing === 'qoj'} onSync={() => syncOne('qoj').then(() => undefined)} onOpenSettings={configureAccounts} notify={notify} /> :
       embeddedTracker ? null :
      <DashboardPage platform={selectedPlatform} platformAccounts={selectedPlatform ? accounts[selectedPlatform] : []} accountFilter={accountFilter} setAccountFilter={setAccountFilter} sourceFilter={sourceFilter} setSourceFilter={setSourceFilter} timeScope={timeScope} setTimeScope={setTimeScope} range={range} metric={metric} setMetric={setMetric} timeZone={timeZone} snapshot={snapshot} solvedGains={solvedGains} loading={loading} syncing={syncing} syncTip={syncTip} syncProgress={syncProgress} onSync={() => selectedPlatform ? syncOne(selectedPlatform) : syncAll()} onDay={openDay} onDifficulty={openDifficulty} onPlatform={switchPlatform} onOpenSettings={configureAccounts} />}
      {mountedTracker && <div className={`tracker-keepalive-layer ${embeddedTracker === mountedTracker ? 'active' : ''}`} aria-hidden={embeddedTracker !== mountedTracker}><ExternalTrackerPage tracker={mountedTracker} accounts={accounts[mountedTracker] || []} /></div>}
    </main>
    {!isTauri() && <StudyAssistant visible={assistantVisible} expanded={assistantExpanded} onExpand={setAssistantExpanded} onClose={closeAssistant} />}
    <DayDrawer detail={dayDetail} loading={dayLoading} timeZone={timeZone} onClose={closeDay} />
    <DifficultyDrawer detail={difficultyDetail} loading={difficultyLoading} timeZone={timeZone} onClose={closeDifficulty} />
    <RelationshipNotice events={watchedNotifications} timeZone={timeZone} onDismiss={(eventId) => { void dismissWatched(eventId); }} />
    {availableUpdate && page !== 'about' && <aside className={`update-notice ${updateNoticeMinimized ? 'minimized' : ''}`} aria-live="polite">{updateNoticeMinimized ? <div className="update-compact"><strong>更新 v{availableUpdate.latestVersion}</strong><span>{installingUpdate ? updateStage === 'installing' ? '安装中' : updateProgress == null ? '下载中' : `${updateProgress}%` : '待安装'}</span>{installingUpdate && updateStage !== 'installing' && <button onClick={() => void cancelUpdate()}>取消下载</button>}<button aria-label="展开更新窗口" onClick={() => setUpdateNoticeMinimized(false)}><Maximize2 size={15} /></button></div> : <><button className="update-minimize" aria-label="最小化更新窗口" onClick={() => setUpdateNoticeMinimized(true)}><Minus size={16} /></button><button className="update-dismiss" aria-label="稍后提醒" disabled={installingUpdate} onClick={dismissUpdate}><X size={15} /></button><small lang="en">UPDATE AVAILABLE</small><strong>OJ Insight v{availableUpdate.latestVersion}</strong><span>{installingUpdate ? updateStage === 'installing' ? '正在安装更新…' : updateStage === 'verifying' ? '下载完成，正在校验…' : `正在下载${updateProgress == null ? '…' : ` · ${updateProgress}%`}` : availableUpdate.installable === false ? '这个版本暂时需要从 Release 页面下载安装。' : syncing ? '当前正在同步数据，完成后即可安装更新。' : '新版本已经准备好，可以直接在应用内完成更新。'}</span>{installingUpdate && <i><b style={{ width: `${updateProgress || 4}%` }} /></i>}<div>{installingUpdate && updateStage !== 'installing' ? <button onClick={() => void cancelUpdate()}>取消下载</button> : <button disabled={installingUpdate} onClick={skipUpdate}>跳过此版本</button>}<button className="primary" disabled={installingUpdate || (availableUpdate.installable !== false && !!syncing)} onClick={() => availableUpdate.installable === false ? openRelease() : void installUpdate()}><Download size={14} />{availableUpdate.installable === false ? '手动下载' : installingUpdate ? '更新中' : syncing ? '等待同步' : '立即更新'}</button></div></>}</aside>}
    {onboardingStep !== null && <OnboardingWizard step={onboardingStep} onStep={setOnboardingStep} accounts={accounts} statuses={statuses} syncing={syncing} progress={syncProgress} onSaved={async () => { await loadAccounts(); }} onSync={() => syncAll()} onFinish={(destination) => { setOnboardingStep(null); if (destination) setPage(destination); }} />}
    {toast && <div className="toast">{toast}</div>}
  </div></LocaleProvider>;
}
