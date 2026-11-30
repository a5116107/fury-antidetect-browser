// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.manager;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.content.res.ColorStateList;
import android.os.Bundle;
import android.text.InputType;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.View;
import android.view.WindowManager;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.TextView;
import java.text.DateFormat;
import java.util.Date;
import org.json.JSONArray;
import org.json.JSONObject;

public final class MainActivity extends Activity implements ManagerApp.Listener {
    ManagerApp model;
    LinearLayout content;
    ScrollView currentScroll;
    String visibleSection="";
    int ink, muted, card, accent, line, tint;
    int dp(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }

    @Override public void onCreate(Bundle state) { super.onCreate(state); model=(ManagerApp)getApplication(); }
    @Override public void onResume() { super.onResume(); model.listener=this; render(); model.trackDeviceState(); }
    @Override public void onPause() { if(model.listener==this)model.listener=null; model.main.removeCallbacks(model.deviceRefresh); super.onPause(); }
    @Override public void changed() { if(!isFinishing()) render(); }

    TextView text(String value, int size, boolean bold) {
        TextView view=new TextView(this); view.setText(value); view.setTextSize(size); view.setTextColor(ink);
        view.setPadding(0,dp(5),0,dp(5)); if(bold)view.setTypeface(null,Typeface.BOLD);
        content.addView(view); return view;
    }
    Button button(String title, boolean enabled, Runnable action) {
        Button view=new Button(this); view.setText(title); view.setAllCaps(false); view.setMinHeight(dp(48));
        view.setTextSize(15);view.setTextColor(ink);view.setStateListAnimator(null);
        view.setBackground(shape(card,line));view.setBackgroundTintList(new ColorStateList(
            new int[][]{new int[]{-android.R.attr.state_enabled},new int[]{android.R.attr.state_pressed},new int[]{}},
            new int[]{line,tint,card}));
        view.setEnabled(enabled&&!model.busy);view.setAlpha(enabled&&!model.busy?1f:.5f);
        view.setOnClickListener(v->action.run());return view;
    }
    GradientDrawable shape(int fill,int stroke){
        GradientDrawable result=new GradientDrawable();result.setColor(fill);result.setCornerRadius(dp(12));
        result.setStroke(dp(1),stroke);return result;
    }
    void action(String title, boolean enabled, Runnable action) {
        Button view=button(title,enabled,action);
        LinearLayout.LayoutParams params=new LinearLayout.LayoutParams(-1,dp(48));params.setMargins(0,dp(6),0,dp(2));
        content.addView(view,params);
        if(title.equals("验证并连接")){
            view.setBackgroundTintList(ColorStateList.valueOf(accent));view.setTextColor(card);
        }
    }
    EditText field(String label,String value,int type) {
        text(label,14,true);EditText view=input(label,value,type);
        LinearLayout.LayoutParams params=new LinearLayout.LayoutParams(-1,-2);params.setMargins(0,dp(2),0,dp(8));
        content.addView(view,params);return view;
    }
    EditText input(String label,String value,int type){
        EditText view=new EditText(this);view.setInputType(type);view.setSingleLine(true);
        view.setText(value);view.setTextSize(16);view.setMinHeight(dp(48));view.setContentDescription(label);
        view.setTextColor(ink);view.setPadding(dp(14),dp(10),dp(14),dp(10));view.setBackground(shape(card,line));
        view.setSaveEnabled(false);view.setEnabled(!model.busy);return view;
    }
    void track(EditText view,java.util.function.Consumer<String> update){view.addTextChangedListener(new TextWatcher(){
        public void beforeTextChanged(CharSequence s,int start,int count,int after){}
        public void onTextChanged(CharSequence s,int start,int before,int count){update.accept(s.toString());}
        public void afterTextChanged(Editable value){}
    });}
    void notice(String value) {
        TextView view=text(value,14,false);view.setTextColor(muted);view.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
    }

    void render() {
        final int previousY=currentScroll!=null&&model.tab.equals("devices")&&visibleSection.equals("devices")?currentScroll.getScrollY():0;
        boolean landscape=getResources().getConfiguration().orientation==Configuration.ORIENTATION_LANDSCAPE;
        boolean dark=(getResources().getConfiguration().uiMode&Configuration.UI_MODE_NIGHT_MASK)==Configuration.UI_MODE_NIGHT_YES;
        ink=Color.parseColor(dark?"#F1F3FA":"#1D2433"); muted=Color.parseColor(dark?"#B9C1D4":"#535F76");
        card=Color.parseColor(dark?"#202633":"#FFFFFF"); accent=Color.parseColor(dark?"#ADBCFF":"#3E5BD9");
        line=Color.parseColor(dark?"#3C465B":"#D8DFEB");tint=Color.parseColor(dark?"#303951":"#E8ECFF");
        ScrollView scroll=new ScrollView(this);scroll.setFillViewport(true);scroll.setClipToPadding(false);
        content=new LinearLayout(this);content.setOrientation(LinearLayout.VERTICAL);content.setPadding(dp(24),dp(landscape?12:24),dp(24),dp(28));
        content.setFocusableInTouchMode(true);content.requestFocus();
        scroll.addView(content);setContentView(scroll);
        currentScroll=scroll;visibleSection=model.tab;
        if(previousY>0)scroll.post(()->scroll.scrollTo(0,previousY));
        // Apply actual system insets, including Android 15 edge-to-edge and IME.
        scroll.setOnApplyWindowInsetsListener((view,insets)->{
            if(android.os.Build.VERSION.SDK_INT>=30){
                android.graphics.Insets bounds=insets.getInsets(WindowInsets.Type.systemBars()|WindowInsets.Type.ime());
                view.setPadding(bounds.left,bounds.top,bounds.right,bounds.bottom);
            }else legacyInsets(view,insets);
            return insets;
        });scroll.requestApplyInsets();
        if(!landscape)text("FURY",13,true).setTextColor(accent);
        boolean paired=model.node!=null&&!model.node.token.isEmpty();
        if(!paired)getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        else getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
        text(paired?"环境随行":"连接你的工作台",landscape?20:28,true);
        if(model.busy){ProgressBar progress=new ProgressBar(this,null,android.R.attr.progressBarStyleHorizontal);progress.setIndeterminate(true);progress.setContentDescription("正在连接主机");content.addView(progress);}
        if(!model.message.isEmpty())notice(model.message);
        if(!paired){pairForm();return;}
        notice(model.node.name+" · "+(model.online?"已连接 · TLS 已验证":"离线 · 上次记录"));
        long updated=model.snapshot.optLong("updated");
        if(updated>0)notice("上次读取 "+DateFormat.getDateTimeInstance(DateFormat.SHORT,DateFormat.SHORT).format(new Date(updated)));
        LinearLayout tabs=new LinearLayout(this);
        for(String tab:new String[]{"profiles","devices","tasks"}){
            if(!ApiPolicy.granted(model.scopes,ApiPolicy.sectionScope(tab)))continue;
            String title=tab.equals("profiles")?"环境":tab.equals("devices")?"设备":"任务";
            Button b=button((model.tab.equals(tab)?"● ":"")+title,true,()->{model.tab=tab;model.query="";model.cursor="";model.refresh();});
            if(model.tab.equals(tab)){b.setBackgroundTintList(ColorStateList.valueOf(tint));b.setTextColor(accent);b.setSelected(true);}
            LinearLayout.LayoutParams params=new LinearLayout.LayoutParams(0,dp(48),1);params.setMargins(0,dp(8),dp(4),dp(12));
            tabs.addView(b,params);
        }content.addView(tabs);
        String searchLabel=model.tab.equals("profiles")?"搜索环境":model.tab.equals("devices")?"搜索设备":"搜索任务";
        EditText search=landscape?input(searchLabel,model.query,InputType.TYPE_CLASS_TEXT):field(searchLabel,model.query,InputType.TYPE_CLASS_TEXT);
        track(search,value->model.query=value);
        LinearLayout tools=new LinearLayout(this);
        if(landscape){search.setHint(searchLabel);search.setHintTextColor(muted);tools.addView(search,new LinearLayout.LayoutParams(0,dp(48),1));}
        Button searchButton=button("搜索",true,()->{model.query=search.getText().toString().trim();model.refresh();});
        LinearLayout.LayoutParams searchParams=new LinearLayout.LayoutParams(landscape?dp(80):0,dp(48),landscape?0:1);
        searchParams.setMargins(landscape?dp(6):0,0,dp(6),0);tools.addView(searchButton,searchParams);
        tools.addView(button("刷新",true,model::refresh),new LinearLayout.LayoutParams(landscape?dp(80):0,dp(48),landscape?0:1));content.addView(tools);
        if(!model.online)notice("离线记录仅供查看。重新连接并刷新后才开放操作。");
        JSONArray rows=model.snapshot.optJSONArray(model.tab);
        if(rows==null||rows.length()==0)notice(model.busy?"正在读取…":model.tab.equals("tasks")?"暂无可见的本机任务":model.tab.equals("devices")?"没有匹配的设备，请在主机创建并准备设备":"没有匹配的环境");
        else for(int i=0;i<rows.length();i++){
            JSONObject row=rows.optJSONObject(i);if(row==null)continue;
            if(model.tab.equals("profiles"))profile(row);else if(model.tab.equals("devices"))device(row);else task(row);
        }
        if(!model.cursor.isEmpty())action("加载更多",model.online,()->model.load(true));
        action("断开此节点",true,()->new AlertDialog.Builder(this).setTitle("清除本机连接凭据？")
            .setMessage("保留节点名称；不会停止或删除远端环境。重新使用需要再次配对。")
            .setNegativeButton("保留连接",null).setPositiveButton("断开连接",(d,w)->model.disconnect()).show());
    }
    @SuppressWarnings("deprecation")
    void legacyInsets(View view,WindowInsets insets){view.setPadding(insets.getSystemWindowInsetLeft(),insets.getSystemWindowInsetTop(),insets.getSystemWindowInsetRight(),insets.getSystemWindowInsetBottom());}
    void pairForm(){
        notice("在电脑的设置 → 本地 API 创建最小权限令牌，通过明确的 TLS 入口连接。仅在本机验证和保存。");
        Node old=model.node;
        EditText name=field("节点名称",model.draftName!=null?model.draftName:old==null?"我的工作台":old.name,InputType.TYPE_CLASS_TEXT);
        EditText url=field("HTTPS 节点地址",model.draftUrl!=null?model.draftUrl:old==null?"":old.url,InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_URI);
        EditText pin=field("证书 SHA256 指纹",model.draftPin!=null?model.draftPin:old==null?"":old.pin,InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        track(name,value->model.draftName=value);track(url,value->model.draftUrl=value);track(pin,value->model.draftPin=value);
        EditText token=field("访问令牌（仅此次显示）","",InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_PASSWORD);
        for(EditText view:new EditText[]{name,url,pin})view.setImeOptions(EditorInfo.IME_ACTION_NEXT|EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
        token.setImeOptions(EditorInfo.IME_ACTION_DONE|EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
        action("验证并连接",true,()->{
            try{
                Node candidate=new Node(name.getText().toString(),url.getText().toString(),pin.getText().toString(),ApiPolicy.token(token.getText().toString()),
                    old!=null&&old.url.equals(ApiPolicy.endpoint(url.getText().toString()).toString())?old.id:"");
                token.setText("");model.pair(candidate);
            }catch(Exception error){new AlertDialog.Builder(this).setTitle("请检查连接信息").setMessage(error.getMessage()).setPositiveButton("返回修改",null).show();}
        });
        notice("此页面禁止截屏。凭据加密保存在本机；不会复制浏览器 Cookie、代理密码或用户目录。");
        if(old!=null)action("移除此节点记录",true,()->confirm("移除本机节点记录？",
            "用于节点重装或更换身份后的重新配对。只清除本机记录，不改变远端环境。",model::forget));
    }
    void heading(JSONObject row,String status){
        TextView title=text(row.optString("name",row.optString("id")),18,true);
        title.setPadding(0,0,0,dp(4));notice(status);
    }
    LinearLayout resourceCard(){
        LinearLayout parent=content,group=new LinearLayout(this);group.setOrientation(LinearLayout.VERTICAL);
        group.setPadding(dp(16),dp(16),dp(16),dp(16));group.setBackground(shape(card,line));
        LinearLayout.LayoutParams params=new LinearLayout.LayoutParams(-1,-2);params.setMargins(0,dp(12),0,dp(4));
        parent.addView(group,params);content=group;return parent;
    }
    String verdict(String value){
        switch(value){
            case "pass":case "passed":return "通过";
            case "fail":case "failed":return "需处理";
            case "warning":case "warn":return "需注意";
            case "running":return "检测中";
            default:return "待检测或证据不足";
        }
    }
    void device(JSONObject row){
        LinearLayout parent=resourceCard();
        String id=row.optString("id"),state=row.optString("state");
        heading(row,ApiPolicy.state(state));
        notice(row.optInt("ram_mib")/1024+" GiB · "+row.optInt("cores")+" vCPU · "+row.optInt("width")+" × "+row.optInt("height"));
        if(state.equals("needs_recovery"))notice("请先在桌面端恢复并核对设备，手机不会自动重启或更换代理。");
        else if(state.equals("error"))notice("请在桌面端检查节点和设备后处理，数据保持不变。");
        else if(state.equals("starting")||state.equals("stopping"))notice("正在读取实际状态；已提交的操作不会自动重发。");
        String verb=state.equals("running")?"stop":state.equals("stopped")?"start":"";
        if(!verb.isEmpty()&&ApiPolicy.granted(model.scopes,"devices:"+verb))action(verb.equals("start")?"启动设备":"停止设备",model.allowed("devices:"+verb),()->confirm(
            verb.equals("start")?"启动这台设备？":"停止这台设备？",row.optString("name")+" · 应用与数据保留；操作未确认时请先刷新核对。",()->model.command("/v1/devices/"+id+"/"+verb,row.optString("etag"))));
        notice("画面、输入、APK 安装、恢复和删除请在桌面端操作。");
        content=parent;
    }

    void profile(JSONObject row){
        LinearLayout parent=resourceCard();
        String id=row.optString("id");boolean running=row.optBoolean("running");heading(row,running?"运行中":"已停止");
        String verb=running?"stop":"start",scope="profiles:"+verb;
        if(model.scopes.contains(scope)||model.scopes.contains("*"))action(running?"停止环境":"启动环境",model.allowed(scope),()->confirm(
            running?"停止这个环境？":"启动这个环境？",row.optString("name"),()->model.command("/v1/profiles/"+id+"/"+verb)));
        if(model.scopes.contains("health:read")||model.scopes.contains("*"))action("查看体检记录",model.allowed("health:read"),()->model.health(id));
        if(id.equals(model.snapshot.optString("health_profile"))){
            JSONArray reports=model.snapshot.optJSONArray("health");
            if(reports==null||reports.length()==0)notice("待检测 · 主机尚无体检记录");
            else{JSONObject report=reports.optJSONObject(0);notice("体检："+verdict(report.optString("verdict"))+" · "+ApiPolicy.state(report.optString("state")));}
        }
        content=parent;
    }
    void task(JSONObject row){
        LinearLayout parent=resourceCard();
        String id=row.optString("id");boolean cancelled=row.optBoolean("cancelled");
        JSONArray history=row.optJSONArray("history");
        String action=row.optString("action");boolean device=action.equals("device_start")||action.equals("device_stop");
        boolean running=false,effect=false,failed=false;
        if(history!=null)for(int i=0;i<history.length();i++){
            JSONObject run=history.optJSONObject(i);if(run==null)continue;String status=run.optString("state");
            running|=status.equals("running");effect|=status.equals("done")||status.equals("partial");failed|=status.equals("failed");
        }
        heading(row,ApiPolicy.taskSummary(cancelled,row.optBoolean("review_required"),row.optBoolean("paused"),running,effect,failed,device));
        if(device)notice(action.equals("device_start")?"启动 Android 设备":"停止 Android 设备");
        if(history!=null&&history.length()>0){JSONObject run=history.optJSONObject(history.length()-1);if(run!=null){
            notice("最近运行："+ApiPolicy.state(run.optString("state"))+" · "+run.optInt("done")+"/"+run.optInt("total"));
            if(run.optString("code").equals("task.deviceAppliedAfterCancel"))notice("已提交的设备动作已经生效；取消没有发送反向操作，请在主机核对设备。");
            if(run.optString("code").equals("task.deviceAlready"))notice("设备已处于目标状态，本次无需变更。");
        }}
        if(!cancelled&&(model.scopes.contains("tasks:cancel")||model.scopes.contains("*")))action("取消任务",model.allowed("tasks:cancel"),()->confirm("取消这个任务？",device?"停止后续派发；已提交的设备动作仍会核对结果，取消不会撤回已生效的动作。":"取消后不会自动重试。",()->model.command("/v1/tasks/"+id+"/cancel")));
        content=parent;
    }
    void confirm(String title,String detail,Runnable action){new AlertDialog.Builder(this).setTitle(title).setMessage(detail)
        .setNegativeButton("返回",null).setPositiveButton("确认",(d,w)->action.run()).show();}
}
