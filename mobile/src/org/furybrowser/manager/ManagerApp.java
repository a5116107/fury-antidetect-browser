// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.manager;

import android.app.Application;
import android.os.Handler;
import android.os.Looper;
import java.net.URLEncoder;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONObject;

public final class ManagerApp extends Application {
    interface Listener { void changed(); }
    interface Work { void run() throws Exception; }
    final ExecutorService worker = Executors.newSingleThreadExecutor();
    final Handler main = new Handler(Looper.getMainLooper());
    volatile Node node;
    volatile JSONObject snapshot = new JSONObject();
    volatile Set<String> scopes = new HashSet<>();
    volatile boolean busy, online;
    volatile String message = "", query = "", tab = "profiles", cursor = "", pendingDeviceId = "";
    volatile int generation;
    String draftName, draftUrl, draftPin;
    Listener listener;
    Vault vault;

    @Override public void onCreate() {
        super.onCreate(); vault = new Vault(this);
        try {
            node = vault.load(); snapshot = vault.cache();
            if (node != null && !node.token.isEmpty()) refresh();
        } catch (Exception error) {
            try { node = vault.metadata(); vault.disconnect(); } catch (Exception ignored) { node = null; }
            message = "本机凭据需要重新配对，远端环境未改变";
        }
    }
    final Runnable deviceRefresh = () -> {
        if(listener!=null&&online&&!busy&&tab.equals("devices"))refresh();
    };
    void trackDeviceState() {
        main.removeCallbacks(deviceRefresh);
        if(listener==null||busy||!online||!tab.equals("devices"))return;
        JSONArray rows=snapshot.optJSONArray("devices");
        if(rows!=null)for(int i=0;i<rows.length();i++){
            JSONObject row=rows.optJSONObject(i);if(row==null)continue;String state=row.optString("state");
            if(state.equals("starting")||state.equals("stopping")){main.postDelayed(deviceRefresh,3000);return;}
        }
    }
    void changed() { main.post(() -> { if (listener != null) listener.changed(); trackDeviceState(); }); }
    boolean allowed(String scope) { return online && ApiPolicy.granted(scopes,scope); }

    private void work(Work action, boolean write) {
        if (busy) return;
        busy = true; message = ""; final int expected = generation; changed();
        worker.execute(() -> {
            try { action.run(); }
            catch (Exception error) {
                online = false;
                if (error instanceof ApiClient.Problem && ((ApiClient.Problem) error).status == 401) {
                    try { vault.disconnect(); } catch (Exception ignored) { }
                    if (node != null) node = node.withoutToken();
                    scopes = new HashSet<>();
                    message = "连接凭据已失效，请重新配对；远端环境未改变";
                } else if (error instanceof ApiClient.Problem) message = error.getMessage();
                else if (error instanceof javax.net.ssl.SSLException) message = "TLS 证书验证失败，请在主机核对地址、指纹与有效期";
                else message = write ? "操作结果尚未确认，请手动刷新核对；本次操作没有自动重发"
                    : "节点暂时离线，正在展示上次记录；请检查网络后刷新";
            } finally {
                if (generation == expected) { busy = false; changed(); }
            }
        });
    }

    void pair(Node candidate) {
        work(() -> {
            JSONObject identity = ApiClient.request(candidate,"GET","/v1/identity").getJSONObject("data");
            if (!identity.optString("scope").equals("local") || identity.optInt("api_version") != 1
                    || identity.optString("node_id").isEmpty()) throw new ApiClient.Problem(0,"节点身份格式不匹配");
            if (!candidate.id.isEmpty() && !candidate.id.equals(identity.getString("node_id")))
                throw new ApiClient.Problem(0,"节点身份已变化，请在主机重新生成连接信息");
            Set<String> granted = scopeSet(identity.getJSONArray("scopes"));
            String section=ApiPolicy.firstSection(granted);
            Node verified = candidate.authenticated(identity.getString("node_id"));
            JSONObject page = ApiClient.request(verified,"GET","/v1/"+section+"?limit=50");
            JSONArray minimal = new JSONArray();
            JSONArray original = page.getJSONArray("data");
            for(int i=0;i<original.length();i++)minimal.put(summary(section,original.getJSONObject(i)));
            JSONObject fresh = new JSONObject().put(section,minimal)
                    .put("updated",System.currentTimeMillis());
            vault.save(verified); vault.cache(fresh);
            node = verified; scopes = granted; snapshot = fresh;
            cursor = nextCursor(page);
            query = ""; tab = section; online = true; message = "";
            draftName = verified.name; draftUrl = verified.url; draftPin = verified.pin;
        },false);
    }

    static Set<String> scopeSet(JSONArray array) {
        Set<String> result = new HashSet<>();
        for (int i=0;i<array.length();i++) result.add(array.optString(i));
        return result;
    }

    static String nextCursor(JSONObject page) throws Exception {
        JSONObject pagination=page.getJSONObject("pagination");
        return pagination.isNull("next_cursor")?"":pagination.getString("next_cursor");
    }

    static JSONObject profileSummary(JSONObject raw) throws Exception {
        return new JSONObject().put("id",raw.getString("id")).put("name",raw.optString("name"))
            .put("running",raw.optBoolean("running")).put("status",raw.optString("status"));
    }

    static JSONObject summary(String section,JSONObject raw) throws Exception {
        if(section.equals("profiles"))return profileSummary(raw);
        if(!section.equals("devices"))return raw;
        JSONObject result=new JSONObject();
        for(String key:new String[]{"id","name","state","ram_mib","cores","width","height","etag"})
            if(raw.has(key))result.put(key,raw.get(key));
        return result;
    }

    void refresh() { load(false); }
    void load(boolean more) {
        if (node == null || node.token.isEmpty()) return;
        final Node selected = node; final String requested = tab, search = query, after = more ? cursor : "";
        work(() -> {
            JSONObject identity = ApiClient.request(selected,"GET","/v1/identity").getJSONObject("data");
            if (!selected.id.equals(identity.optString("node_id"))) throw new ApiClient.Problem(0,"节点身份变化，请重新配对");
            scopes = scopeSet(identity.getJSONArray("scopes"));
            String section=ApiPolicy.granted(scopes,ApiPolicy.sectionScope(requested))?requested:ApiPolicy.firstSection(scopes);
            tab=section;
            String scope = ApiPolicy.sectionScope(section);
            if (!ApiPolicy.granted(scopes,scope)) throw new ApiClient.Problem(403,"此连接没有此列表的读取权限");
            JSONArray saved=snapshot.optJSONArray(section);
            int limit=section.equals("devices")&&!more&&saved!=null?Math.min(200,Math.max(50,saved.length())):50;
            String path = "/v1/" + section + "?limit="+limit+"&search=" + URLEncoder.encode(search,"UTF-8");
            if (!after.isEmpty()) path += "&cursor=" + URLEncoder.encode(after,"UTF-8");
            JSONObject reply = ApiClient.request(selected,"GET",path);
            JSONArray rows = more ? new JSONArray(snapshot.optJSONArray(section).toString()) : new JSONArray();
            JSONArray incoming = reply.getJSONArray("data");
            for (int i=0;i<incoming.length();i++) {
                JSONObject raw = incoming.getJSONObject(i);
                // Resource summaries are allowlisted before entering the offline cache.
                rows.put(summary(section,raw));
            }
            JSONObject fresh = new JSONObject(snapshot.toString()).put(section,rows).put("updated",System.currentTimeMillis());
            vault.cache(fresh); snapshot = fresh; online = true;
            if(section.equals("devices")&&!pendingDeviceId.isEmpty())for(int i=0;i<rows.length();i++){
                JSONObject observed=rows.getJSONObject(i);
                if(!observed.optString("id").equals(pendingDeviceId))continue;
                String state=observed.optString("state");
                if(!state.equals("starting")&&!state.equals("stopping")){
                    pendingDeviceId="";
                    message=state.equals("running")||state.equals("stopped")?"设备实际状态已确认":"设备需要在桌面端检查后处理，已停止跟踪本次操作";
                }
                break;
            }
            cursor = nextCursor(reply);
        },false);
    }

    void command(String path) { command(path,null); }
    void command(String path,String etag) {
        final Node selected = node;
        work(() -> {
            ApiClient.request(selected,"POST",path,etag);
            try {
                String[] parts=path.split("/");
                String section=parts[2],id=parts[3];
                JSONArray latest=ApiClient.request(selected,"GET","/v1/"+section+"?limit=1&search="+URLEncoder.encode(id,"UTF-8")).getJSONArray("data");
                if(latest.length()!=1||!latest.getJSONObject(0).optString("id").equals(id))
                    throw new Exception("Resource changed after acknowledgement");
                JSONObject updated=summary(section,latest.getJSONObject(0));
                JSONObject fresh=new JSONObject(snapshot.toString());
                JSONArray rows=fresh.optJSONArray(section);
                if(rows!=null)for(int i=0;i<rows.length();i++)if(rows.getJSONObject(i).optString("id").equals(id))rows.put(i,updated);
                fresh.put("updated",System.currentTimeMillis());snapshot=fresh;vault.cache(fresh);
                online=true;
                boolean pending=section.equals("devices")&&(updated.optString("state").equals("starting")||updated.optString("state").equals("stopping"));
                pendingDeviceId=pending?id:"";
                message=pending?"设备启停请求已提交，正在读取实际状态；不会重复发送操作":"主机已确认操作，状态已更新";
            } catch(Exception readback) {
                online=false;message="主机已确认操作，状态刷新失败；请手动刷新核对";
            }
        },true);
    }

    void health(String id) {
        final Node selected = node;
        work(() -> {
            JSONArray reports = ApiClient.request(selected,"GET","/v1/profiles/"+id+"/health").getJSONArray("data");
            JSONObject fresh = new JSONObject(snapshot.toString()).put("health_profile",id).put("health",reports);
            snapshot = fresh; vault.cache(fresh);
            message = reports.length() == 0 ? "此环境尚无体检记录，未检测项不计通过" : "已读取主机体检记录";
        },false);
    }

    void disconnect() {
        if (busy) return;
        try {
            vault.disconnect(); generation++; online = false; pendingDeviceId=""; scopes = new HashSet<>();
            if (node != null) node = node.withoutToken(); snapshot = new JSONObject();
            message = "已清除本机连接凭据，远端环境保持原样"; changed();
        } catch (Exception error) { message = "本机凭据清除失败，请重试"; changed(); }
    }
    void forget() {
        if(busy)return;
        try{
            vault.forget();generation++;node=null;scopes=new HashSet<>();snapshot=new JSONObject();online=false;
            draftName=null;draftUrl=null;draftPin=null;message="已移除本机节点记录，可以重新核对并配对";changed();
        }catch(Exception error){message="节点记录清除失败，请重试";changed();}
    }
}
