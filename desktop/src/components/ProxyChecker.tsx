// SPDX-License-Identifier: AGPL-3.0-or-later
import { useI18n } from "../i18n";
const PRESETS=["quick","","https://ipapi.co/json/","https://api.ipify.org?format=json"];
export function ProxyChecker({ value, onChange, disabled=false, id="proxy-checker" }: { value:string; onChange:(value:string)=>void; disabled?:boolean; id?:string }) {
  const { t }=useI18n();
  const custom=!PRESETS.includes(value);
  return <div className="proxyChecker"><label htmlFor={id}>{t("bi.checker")}</label>
    <select id={id} value={custom ? "custom" : value} disabled={disabled} onChange={e => onChange(e.target.value === "custom" ? "https://" : e.target.value)}>
      <option value="quick">{t("bi.quick")}</option><option value="">{t("bi.default")}</option>
      <option value={PRESETS[2]}>ipapi.co</option><option value={PRESETS[3]}>ipify</option><option value="custom">{t("bi.custom")}</option>
    </select>{custom && <input id={`${id}-url`} aria-label={t("bi.customUrl")} type="url" maxLength={2048} value={value} disabled={disabled} autoComplete="off" onChange={e=>onChange(e.target.value)} />}
  </div>;
}
