import { ExternalLink } from 'lucide-react';
import { useI18n } from '../lib/i18n';
import { api } from '../services/api';

export function QojLoginButton({ disabled, onError }: { disabled: boolean; onError: (message: string) => void }) {
  const { t } = useI18n();
  return <button type="button" disabled={disabled}
    onClick={() => void api.openExternal('https://qoj.ac/login').catch(error => onError(String(error)))}>
    {t('打开 QOJ 登录页')}<ExternalLink size={14} aria-hidden="true" />
  </button>;
}

export function QojLoginHint() {
  const { t } = useI18n();
  return <small className="qoj-login-help">{t('网页登录状态不会自动带入应用。')}</small>;
}
