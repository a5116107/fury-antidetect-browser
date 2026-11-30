// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.manager;

final class ApiPolicyTest {
    interface Check { void run() throws Exception; }
    static void rejects(Check check) throws Exception {
        try { check.run(); } catch (IllegalArgumentException expected) { return; }
        throw new AssertionError("Invalid connection was accepted");
    }
    public static void main(String[] args) throws Exception {
        for(String value:new String[]{"http://host:1","https://user:pass@host","https://host/path","https://host?token=x","https://host/#x","https://host:0"})
            rejects(()->ApiPolicy.endpoint(value));
        if(!ApiPolicy.endpoint("https://HOST:35443/").toString().equals("https://host:35443"))throw new AssertionError("normalization");
        rejects(()->ApiPolicy.token("a\r\nAuthorization: Bearer x"));
        rejects(()->ApiPolicy.fingerprint("a"));
        String pin=java.util.HexFormat.of().formatHex(java.security.MessageDigest.getInstance("SHA-256").digest(new byte[]{1}));
        if(!ApiPolicy.samePin(new byte[]{1},pin)||ApiPolicy.samePin(new byte[]{2},pin))throw new AssertionError("pin mismatch");
        if(!ApiPolicy.route("POST","/v1/profiles/a/start")||!ApiPolicy.route("GET","/v1/tasks?limit=50"))throw new AssertionError("management route");
        for(String path:new String[]{"/v1/ipc","/v1/adb","/v1/tasks/a/execute","https://host/v1/identity","/v1/profiles/a/start\r\n"})
            if(ApiPolicy.route("POST",path))throw new AssertionError("unexpected route");
        if(!ApiPolicy.route("GET","/v1/devices?limit=50")||!ApiPolicy.route("POST","/v1/devices/a/start")||!ApiPolicy.route("POST","/v1/devices/a/stop"))throw new AssertionError("Minimal cloud device management");
        for(String path:new String[]{"/v1/devices","/v1/devices/a/call","/v1/devices/a/install","/v1/devices/a/delete","/v1/devices/a/recover"})
            if(ApiPolicy.route("POST",path))throw new AssertionError("Desktop-only device action");
        if(!ApiPolicy.firstSection(java.util.Set.of("status:read","devices:read")).equals("devices"))throw new AssertionError("Device-only pairing must not need browser access");
        if(!ApiPolicy.firstSection(java.util.Set.of("status:read","tasks:read")).equals("tasks"))throw new AssertionError("Task-only pairing");
        if(ApiPolicy.granted(java.util.Set.of("*"),"devices:read")||!ApiPolicy.granted(java.util.Set.of("*"),"profiles:read"))throw new AssertionError("Legacy grants stay unchanged");
        rejects(()->ApiPolicy.firstSection(java.util.Set.of("devices:start")));
        rejects(()->ApiPolicy.etag("a\r\nInjected: true"));
        rejects(()->ApiPolicy.etag(null));
        if(!ApiPolicy.problem(409,true,"pool.exhausted").contains("代理池")||!ApiPolicy.problem(409,true,"api.deviceRecoveryRequired").contains("桌面端"))throw new AssertionError("Device failures need actionable recovery");
        String etag="\""+"ab".repeat(32)+"\"";
        if(!ApiPolicy.etag(etag).equals(etag))throw new AssertionError("Opaque version validator");
        if(!ApiPolicy.problem(502,false).contains("上次记录")||!ApiPolicy.problem(502,true).contains("没有自动重发"))
            throw new AssertionError("Read failure and unconfirmed write need distinct recovery guidance");
        if(!ApiPolicy.problem(401,false).contains("重新配对")||!ApiPolicy.problem(429,false).contains("稍后"))
            throw new AssertionError("Revocation and throttling need actionable messages");
        if(!ApiPolicy.state("done").equals("已完成")||!ApiPolicy.state("partial").equals("部分完成"))throw new AssertionError("Actual scheduler states");
        if(!ApiPolicy.taskSummary(true,false,false,true,false,false,true).startsWith("正在取消"))throw new AssertionError("Running cancellation is not a terminal result");
        if(!ApiPolicy.taskSummary(true,false,false,false,true,false,true).startsWith("有已生效动作"))throw new AssertionError("Cancellation does not conceal applied device effects");
        if(!ApiPolicy.taskSummary(true,false,false,false,false,true,true).startsWith("执行失败"))throw new AssertionError("Device failure survives cancellation");
        if(!ApiPolicy.taskSummary(true,false,false,false,true,false,false).equals("已取消"))throw new AssertionError("Old browser cancellation remains compatible");
        System.out.println("MOBILE_POLICY: PASS (HTTPS, URI, header injection, pins, route allowlist)");
    }
}
