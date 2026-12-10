import PageTitle from '../components/HeadingHelp';
import { useState } from 'react';
import { useI18n } from '../lib/i18n';
import { AlertTriangle, Download, ExternalLink, Github, RefreshCw, X } from 'lucide-react';
import { api } from '../services/api';
import { APP_VERSION } from '../lib/version';
import ojiLogo from '../assets/branding/oji-logo.png';
import type { UpdateInfo } from '../types';

interface Props {
  syncing: string | null;
  availableUpdate: UpdateInfo | null;
  installingUpdate: boolean;
  updateProgress: number | null;
  updateStage: 'checking' | 'downloading' | 'verifying' | 'installing' | null;
  checkUpdate: () => Promise<UpdateInfo>;
  installUpdate: () => Promise<void>;
  cancelUpdate: () => Promise<void>;
}

export default function AboutPage({ syncing, availableUpdate, installingUpdate, updateProgress, updateStage, checkUpdate, installUpdate, cancelUpdate }: Props) {
  const { t } = useI18n();
  const [checked, setChecked] = useState<UpdateInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState('');
  const update = checked || availableUpdate;
  const check = async () => {
    setChecking(true); setError('');
    try { setChecked(await checkUpdate()); } catch (value) { setError(String(value)); } finally { setChecking(false); }
  };

  return <>
    <header className="topbar"><PageTitle title="关于 OJ Insight" description="整合多 OJ 的训练记录。" /></header>
    <section className="about-layout">
      <article className="panel about-card">
        <div className="brand-mark about-mark"><img src={ojiLogo} alt="OJ Insight" /></div>
        <p>{t('版本 {version}', { version: APP_VERSION })}</p>
        {update && <div className={update.updateAvailable ? 'update-state available' : 'update-state'}>
          <strong>{update.updateAvailable
            ? t('发现新版本 · v{version}', { version: update.latestVersion })
            : t('当前已是最新版本')}</strong>
          {update.updateAvailable && (update.installable === false
            ? <button onClick={() => api.openExternal(update.releaseUrl)}><ExternalLink size={14} />{t('手动下载')}</button>
            : <div className="about-update-actions">
              {installingUpdate && updateStage !== 'installing' && <button onClick={() => void cancelUpdate()}><X size={14} />{t('取消下载')}</button>}
              <button onClick={() => void installUpdate()} disabled={installingUpdate || !!syncing}>
                <Download size={14} />
                {installingUpdate ? updateStage === 'installing' ? t('正在安装') : updateProgress == null
                  ? t('下载中') : t('下载进度 {progress}%', { progress: updateProgress })
                  : syncing ? t('同步完成后更新') : t('立即更新')}
              </button>
            </div>)}
        </div>}
        <div className="about-check">
          <button className="primary" onClick={() => void check()} disabled={checking || installingUpdate}>
            <RefreshCw size={15} className={checking ? 'spin' : ''} />{checking ? t('正在检查') : t('检查更新')}
          </button>
        </div>
        {error && <div className="warning">
          <AlertTriangle size={15} /><span>{t('检查更新失败')} · {error}</span>
          <button className="warning-link" onClick={() => api.openExternal(update?.releaseUrl || 'https://github.com/Whalica/OJ_Insight/releases')}>
            {t('手动下载')} <ExternalLink size={13} />
          </button>
        </div>}
        <div className="about-links">
          <button onClick={() => api.openExternal('https://github.com/Whalica/OJ_Insight')}><Github size={16} />{t('GitHub 仓库')}<ExternalLink size={13} /></button>
          <button onClick={() => api.openExternal('https://github.com/Whalica/OJ_Insight/issues')}><AlertTriangle size={16} />{t('Issue 反馈')}<ExternalLink size={13} /></button>
        </div>
      </article>
    </section>
  </>;
}
