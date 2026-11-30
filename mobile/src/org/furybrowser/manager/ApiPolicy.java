// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.manager;

import java.net.URI;
import java.security.MessageDigest;
import java.util.Locale;

/** No Android dependency: the connection boundary is exercised on the host too. */
final class ApiPolicy {
    static URI endpoint(String value) {
        URI uri = URI.create(value.trim());
        if(!"https".equalsIgnoreCase(uri.getScheme()))throw new IllegalArgumentException("节点地址需要以 https:// 开头");
        if(uri.getHost()==null)throw new IllegalArgumentException("请检查节点的主机名或 IP 地址");
        if(uri.getRawUserInfo()!=null)throw new IllegalArgumentException("请将令牌填在访问令牌栏，节点地址不包含账号");
        if(uri.getRawQuery()!=null||uri.getRawFragment()!=null)throw new IllegalArgumentException("节点地址不包含查询参数或 # 标记");
        if(uri.getRawPath()!=null&&!uri.getRawPath().isEmpty()&&!uri.getRawPath().equals("/"))throw new IllegalArgumentException("请输入节点根地址，不包含 /v1 等路径");
        if(uri.getPort()==0||uri.getPort()>65535)throw new IllegalArgumentException("节点端口需要为 1–65535");
        return URI.create("https://" + uri.getRawAuthority().toLowerCase(Locale.ROOT));
    }

    static String fingerprint(String value) {
        String pin = value.replace(":", "").replace(" ", "").toLowerCase(Locale.ROOT);
        if (!pin.matches("[a-f0-9]{64}")) throw new IllegalArgumentException("证书指纹需要 64 位 SHA256");
        return pin;
    }

    static String token(String value) {
        String token = value.trim();
        if (!token.matches("[a-fA-F0-9]{64}")) throw new IllegalArgumentException("请输入主机创建的访问令牌");
        return token;
    }

    static boolean samePin(byte[] der, String expected) throws Exception {
        byte[] actual = MessageDigest.getInstance("SHA-256").digest(der);
        byte[] wanted = new byte[32];
        for (int i = 0; i < wanted.length; i++) wanted[i] = (byte) Integer.parseInt(expected.substring(i * 2, i * 2 + 2), 16);
        return MessageDigest.isEqual(actual, wanted);
    }

    static boolean route(String method, String path) {
        String id = "[a-zA-Z0-9_.-]{1,128}";
        if (path.indexOf('\r') >= 0 || path.indexOf('\n') >= 0 || path.indexOf('#') >= 0) return false;
        if (method.equals("GET")) return path.matches("/v1/(identity|profiles|tasks)(\\?[^\\s]*)?")
                || path.matches("/v1/profiles/" + id + "/health");
        return method.equals("POST") && (path.matches("/v1/profiles/" + id + "/(start|stop)")
                || path.matches("/v1/tasks/" + id + "/cancel"));
    }

    static String state(String value) {
        switch(value){
            case "pending":case "queued":case "scheduled":return "等待执行";
            case "running":return "运行中";
            case "done":case "succeeded":case "completed":case "complete":return "已完成";
            case "partial":return "部分完成";
            case "failed":case "error":return "执行失败";
            case "cancelled":return "已取消";
            case "interrupted":return "已中断";
            case "skipped":return "无需变更或已跳过";
            default:return "待确认";
        }
    }

    static String taskSummary(boolean cancelled, boolean review, boolean paused,
            boolean running, boolean effect, boolean failed, boolean device) {
        if(cancelled){
            if(running)return "正在取消 · 核对实际结果";
            if(device&&effect)return "有已生效动作 · 请核对设备";
            if(device&&failed)return "执行失败 · 请核对设备";
            return "已取消";
        }
        return review?"需要在主机确认":paused?"已暂停":running?"运行中":"已登记";
    }

    static String problem(int status, boolean write) {
        switch(status){
            case 401:return "连接凭据已过期或撤销，请重新配对";
            case 403:return "此连接没有操作权限，请在主机调整授权后重新配对";
            case 404:return "此环境或任务已变更，请刷新列表后核对";
            case 409:return "主机状态已变化，请刷新核对后再操作";
            case 429:return "请求较频繁，请稍后刷新";
            default:return write?"操作结果尚未确认，请手动刷新核对；本次操作没有自动重发"
                :"节点暂时离线，正在展示上次记录；请检查连接后刷新";
        }
    }
}
