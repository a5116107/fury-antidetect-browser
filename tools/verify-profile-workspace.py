#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Actual packaged profile workspace in disposable native/SQLite data."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import contextlib
import ctypes
import http.server
import json
from pathlib import Path
import runpy
import shutil
import socket
import sqlite3
import subprocess
import sys
import time
import threading
import urllib.request
import urllib.parse
import uuid
import zipfile
from xml.sax.saxutils import escape

sys.stdout.reconfigure(encoding='utf-8',errors='replace')
sys.stderr.reconfigure(encoding='utf-8',errors='replace')

def workbook_fixture(home):
    rows=[['name','proxy','notes','tags','start_urls'],
        ['XLSX Alpha','Saved A','Retained, "quoted"\n第二行','xlsx;alpha','about:blank'],
        ['XLSX Beta','socks5://WORKBOOK-session-B:XLSX_PROXY_SECRET@gateway.invalid:1080','Exact second note','xlsx','https://example.invalid/start']]
    sheets=[('Review first',[['name','notes'],['Not imported','Other sheet retained']]),('Import selected',rows),('Empty',[])]
    content={'[Content_Types].xml':'<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>',
        '_rels/.rels':'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        'xl/workbook.xml':'<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>'+''.join(f'<sheet name="{name}" sheetId="{i}" r:id="rId{i}"/>' for i,(name,_) in enumerate(sheets,1))+'</sheets></workbook>',
        'xl/_rels/workbook.xml.rels':'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'+''.join(f'<Relationship Id="rId{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i}.xml"/>' for i in range(1,len(sheets)+1))+'</Relationships>'}
    for i,(_,data) in enumerate(sheets,1):
        content[f'xl/worksheets/sheet{i}.xml']='<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>'+''.join('<row r="'+str(r)+'">'+''.join(f'<c r="{chr(65+c)}{r}" t="inlineStr"><is><t xml:space="preserve">{escape(value)}</t></is></c>' for c,value in enumerate(row))+'</row>' for r,row in enumerate(data,1))+'</sheetData></worksheet>'
    for filename,parts in [('profiles.xlsx',content),('formula.xlsx',{**content,'xl/worksheets/sheet1.xml':'<worksheet><sheetData><row><c r="A1"><f>1+1</f><v>2</v></c></row></sheetData></worksheet>'})]:
        with zipfile.ZipFile(home/filename,'w',zipfile.ZIP_DEFLATED) as archive:
            for name,body in parts.items():archive.writestr(name,body)
    (home/'damaged.xlsx').write_bytes(b'PRIVATE_INVALID_FILE_BYTES')
    with (home/'large.xlsx').open('wb') as file:file.truncate(4*1024*1024+1)


def workbook_scope(agent):
    project=agent.call('projects.create',dict(name='XLSX workspace',notes=''))['id']
    snapshot=agent.call('profileGroups.list',dict(project_id=project))
    agent.call('profileGroups.edit',dict(project_id=project,edit=dict(expected_revision=snapshot['revision'],change=dict(action='create',name='XLSX imported'))))


def workbook_readback(agent,original):
    rows=agent.call('profiles.list');assert {p['name'] for p in rows}=={'XLSX Alpha','XLSX Beta'}
    assert len({p['fp_seed'] for p in rows})==2
    profiles={p['name']:p for p in rows}
    assert profiles['XLSX Alpha']['notes']=='Retained, "quoted"\n第二行'
    assert profiles['XLSX Alpha']['tags']==['xlsx','alpha']
    assert profiles['XLSX Beta']['notes']=='Exact second note'
    existing=next(id for id,p in original.items() if p['name']=='Saved A')
    assert profiles['XLSX Alpha']['proxy_id']==existing
    proxy=agent.call('proxies.get',dict(id=profiles['XLSX Beta']['proxy_id']))
    assert (proxy['kind'],proxy['username'],proxy['password'])==('socks5','WORKBOOK-session-B','XLSX_PROXY_SECRET')
    assert len(agent.call('proxies.list'))==len(original)+1
    for id,before in original.items():
        after=agent.call('proxies.get',dict(id=id))
        assert all(after[key]==before[key] for key in ['id','name','kind','host','port','username','password'])
    assert not agent.call('status')['running']
    project=next(p['id'] for p in agent.call('projects.list') if p['name']=='XLSX workspace')
    assert {p['project_id'] for p in rows}=={project}
    groups=agent.call('profileGroups.list',dict(project_id=project))
    assert len(groups['members'])==2 and all(m['group_id']==groups['groups'][0]['id'] for m in groups['members']), groups
    return {p['id']:(p['proxy_id'],p['notes'],p['fp_seed']) for p in rows}

def proxy_identity_fixture(agent):
    original={}
    for name,host,user in [('Saved A','gateway.invalid','ACCOUNT-session-A'),('Repeated label','other-a.invalid','other-a'),('Repeated label','other-b.invalid','other-b')]:
        id=agent.call('proxies.upsert',dict(id='',name=name,kind='http',host=host,port=1080,username=user,password='CSV_PROXY_SECRET',rotate_url=None,checker_url=None))['id']
        original[id]=agent.call('proxies.get',dict(id=id))
    return original


def proxy_identity_readback(agent,original,prefix="CSV"):
    rows=agent.call('profiles.list');assert len(rows)==6, 'Only six selected migration/import rows create environments'
    assert len({p['fp_seed'] for p in rows})==6, 'Each imported environment keeps an independent fingerprint'
    assert not agent.call('status')['running'], 'Proxy assignment never starts a browser or probes a provider'
    profiles={p['name']:p for p in rows};proxies={p['id']:p for p in agent.call('proxies.list')}
    existing=next(id for id,p in original.items() if p['name']=='Saved A')
    assert profiles[f"{prefix} Existing"]['proxy_id']==profiles[f"{prefix} Named"]['proxy_id']==existing
    assert profiles[f"{prefix} Session B"]['proxy_id']==profiles[f"{prefix} B repeat"]['proxy_id']!=existing
    expected={f"{prefix} Session B":('http','ACCOUNT-session-B','CSV_PROXY_SECRET'),
        f"{prefix} Password":('http','ACCOUNT-session-A','CSV_CHANGED_SECRET'),
        f"{prefix} Protocol":('socks5','ACCOUNT-session-A','CSV_PROXY_SECRET')}
    for name,identity in expected.items():
        p=proxies[profiles[name]['proxy_id']]
        assert (p['kind'],p['username'],p['password'])==identity, 'Exact protocol and session credentials remain attached to their row'
    assert len({profiles[name]['proxy_id'] for name in [f"{prefix} Existing",*expected]})==4
    assert len(proxies)==len(original)+3, 'No duplicate record, deleted original or host-only merging'
    for id,before in original.items():
        after=agent.call('proxies.get',dict(id=id))
        assert all(after[key]==before[key] for key in ['id','name','kind','host','port','username','password','rotate_url','checker_url']), 'Original proxy configuration is unchanged'
    with contextlib.closing(sqlite3.connect(agent.home/'fury.db')) as db:
        assert all(value.startswith('fury:v1:') and 'CSV_' not in value for (value,) in db.execute('SELECT password FROM proxies')), 'Proxy secrets remain encrypted at rest'
    return {p['name']:p['proxy_id'] for p in rows}


@contextlib.contextmanager
def vendor_proxy_origin():
    definitions=[
        ('existing','Existing','http','GATEWAY.INVALID','ACCOUNT-session-A','CSV_PROXY_SECRET'),
        ('session-b','Session B','http','gateway.invalid','ACCOUNT-session-B','CSV_PROXY_SECRET'),
        ('repeat-b','B repeat','http','gateway.invalid','ACCOUNT-session-B','CSV_PROXY_SECRET'),
        ('password','Password','http','gateway.invalid','ACCOUNT-session-A','CSV_CHANGED_SECRET'),
        ('protocol','Protocol','socks5','gateway.invalid','ACCOUNT-session-A','CSV_PROXY_SECRET'),
        ('named','Named','http','gateway.invalid','ACCOUNT-session-A','CSV_PROXY_SECRET'),
    ]
    rows=[dict(profile_id=id,name='Migration '+suffix,user_proxy_config=dict(proxy_type=kind,proxy_host=host,
        proxy_port=1080,proxy_user=user,proxy_password=password),fbcc_proxy_acc_id='vendor-saved-a' if id=='named' else '')
        for id,suffix,kind,host,user,password in definitions]
    calls=[]
    class Vendor(http.server.BaseHTTPRequestHandler):
        def log_message(self,*args):pass
        def do_POST(self):
            request=json.loads(self.rfile.read(int(self.headers.get('Content-Length','0'))))
            calls.append(('POST',self.path))
            if self.path=='/api/v2/browser-profile/list':
                assert request['page']==1 and request['limit']==100
                self.reply(dict(list=rows,total_pages=1))
            else:
                assert self.path=='/api/v2/proxy-list/list' and request['proxy_id']==['vendor-saved-a']
                self.reply(dict(list=[dict(type='http',host='gateway.invalid',port=1080,user='ACCOUNT-session-A',password='CSV_PROXY_SECRET')]))
        def do_GET(self):
            address=urllib.parse.urlsplit(self.path)
            assert address.path=='/api/v2/browser-profile/cookies'
            assert urllib.parse.parse_qs(address.query)['profile_id'][0] in {row['profile_id'] for row in rows}
            calls.append(('GET',address.path));self.reply(dict(cookies=[]))
        def reply(self,data):
            raw=json.dumps(dict(code=0,msg='Success',data=data)).encode()
            self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(raw)))
            self.end_headers();self.wfile.write(raw)
    server=http.server.ThreadingHTTPServer(('127.0.0.1',0),Vendor)
    thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
    try:yield f'http://127.0.0.1:{server.server_address[1]}',calls
    finally:server.shutdown();server.server_close();thread.join(timeout=3)


def assert_vendor_proxy_calls(calls):
    assert calls==[('POST','/api/v2/browser-profile/list')]+[('GET','/api/v2/browser-profile/cookies')]*5+[
        ('POST','/api/v2/proxy-list/list'),('GET','/api/v2/browser-profile/cookies')], 'Only the explicitly selected local migration API was used'


def run_workspace_linux(args):
    import gi
    gi.require_version('Atspi','2.0')
    from gi.repository import Atspi,GLib
    helper=runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    linux=runpy.run_path(str(Path(__file__).with_name('verify-linux.py')))
    focus=runpy.run_path(str(Path(__file__).with_name('verify-focus.py')))
    wait=runpy.run_path(str(Path(__file__).with_name('verify-backup.py')))['wait']
    with helper['fixture_home']('fury-profile-workspace-native-') as name:
        home=Path(name);agent=helper['Agent'](args.agent.resolve(),args.core.resolve(),home)
        try:
            agent.start()
            if args.activity:
                persona=next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
                _,history=retained_history(home,agent,persona)
                original=history.read_bytes()
            else:
                original=proxy_identity_fixture(agent)
                if args.xlsx:workbook_scope(agent)
            with contextlib.ExitStack() as native:
                args.native_log_name=None if args.activity else ('vendor-proxy-linux-desktop-native.log' if args.vendor_proxies else 'csv-proxy-linux-desktop-native.log')
                nodes,_,app=focus['native_linux_client'](args,agent,home,native)
                def chooser_nodes():
                    root=Atspi.get_desktop(0);queue=[root.get_child_at_index(i) for i in range(root.get_child_count())];out=[]
                    while queue and len(out)<3500:
                        node=queue.pop(0)
                        if node is None:continue
                        out.append(node)
                        try:count=node.get_child_count()
                        except GLib.GError as error:
                            if error.domain!='atspi_error':raise
                            continue
                        for index in range(min(count,3500-len(out))):
                            try:child=node.get_child_at_index(index)
                            except GLib.GError as error:
                                if error.domain!='atspi_error':raise
                                continue
                            if child is not None:queue.append(child)
                    return out
                def find(name,roles=None,contains=False,timeout=25,*,enabled=False,scroll=True):
                    controls=[]
                    def locate():
                        assert app.poll() is None,'Actual GTK desktop stays open'
                        try:
                            controls.clear()
                            for node in nodes():
                                title=node.get_name().strip();role=node.get_role();states=node.get_state_set()
                                if role in (Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON,Atspi.Role.COMBO_BOX,Atspi.Role.LIST_ITEM):
                                    controls.append((role.value_nick,title))
                                if not title and (text:=node.get_text_iface()):title=Atspi.Text.get_text(text,0,-1)
                                if (title==name or contains and name in title) and (not roles or role in roles):
                                    if enabled and not states.contains(Atspi.StateType.ENABLED):
                                        continue
                                    if not scroll or states.contains(Atspi.StateType.SHOWING):
                                        return node
                                    node.get_component_iface().scroll_to(Atspi.ScrollType.ANYWHERE)
                                    if node.get_state_set().contains(Atspi.StateType.SHOWING):return node
                        except GLib.GError as error:
                            if error.domain!='atspi_error':raise
                    try:return wait(locate,'Native workspace control '+name,timeout)
                    except AssertionError:
                        print('WORKSPACE_GTK_CONTROL_DIAGNOSTICS',controls[:50],flush=True)
                        raise
                def click(name,roles=(Atspi.Role.PUSH_BUTTON,Atspi.Role.TOGGLE_BUTTON)):
                    assert find(name,roles).get_action_iface().do_action(0)
                if args.activity:
                    def addresses(first,count,revealed=False):
                        suffix='?q=PRIVATE#SECRET' if revealed else ''
                        expected={retained_address(i)+suffix for i in range(first,first+count)}
                        def read():
                            urls=set()
                            try:
                                for node in nodes():
                                    if text:=node.get_text_iface():
                                        value=Atspi.Text.get_text(text,0,-1)
                                        if value.startswith('https://check.invalid/native-'):urls.add(value)
                            except GLib.GError as error:
                                if error.domain!='atspi_error':raise
                                return False
                            return urls==expected
                        wait(read,f'GTK activity page first={first}, count={count}, revealed={revealed}',12)
                    click('History fixture',(Atspi.Role.CHECK_BOX,))
                    if getattr(args, 'build_ui', False):
                        verify_activity_gtk_zoom(app, home, linux, find, click, wait)
                    click('Settings');click('Dark');click('Done')
                    click('Websites & data');click('Visited websites',(Atspi.Role.PAGE_TAB,))
                    click('Read website records');find('check.invalid',(Atspi.Role.PUSH_BUTTON,))
                    click('Retained visits');addresses(0,100)
                    linux['capture_window'](app.pid,900,560,home/'compact.png')
                    click('Show full addresses');addresses(0,100,True)
                    assert find('Hide full addresses').get_component_iface().grab_focus()
                    linux['owned_window'](app.pid,key=0xff0d);addresses(0,100)
                    click('Show full addresses');addresses(0,100,True)
                    click('Next page');addresses(100,40)
                    click('Show full addresses');addresses(100,40,True)
                    click('Previous page');addresses(0,100)
                    click('Show full addresses');addresses(0,100,True)
                    click('Currently open');find('No matching current tabs were observed')
                    click('Retained visits');addresses(0,100)
                    click('Close');click('Settings');click('Light');click('Done')
                    click('Websites & data');click('Visited websites',(Atspi.Role.PAGE_TAB,))
                    click('Read website records');click('Retained visits');addresses(0,100)
                    linux['capture_window'](app.pid,1280,800,home/'normal.png')
                    click('Show full addresses');addresses(0,100,True)
                    assert find('Hide full addresses').get_component_iface().grab_focus()
                    print('ACTIVITY_GTK_PAGING: PASS dark900/light1280, waiting for snapshot expiry',flush=True)
                    find('This temporary view expired',contains=True,timeout=130)
                    addresses(0,100)
                    assert find('Read again').get_state_set().contains(Atspi.StateType.FOCUSED),'Expiry returns focus to reread'
                    linux['owned_window'](app.pid,key=0xff0d)
                    find('check.invalid',(Atspi.Role.PUSH_BUTTON,));click('Retained visits');addresses(0,100)
                    click('Close');linux['owned_window'](app.pid,close=True);app.wait(timeout=12)
                    assert not agent.call('status')['running'] and history.read_bytes()==original
                    print('ACTIVITY_GTK: PASS synthetic SQLite 140 unchanged, 100/40 exact addresses, keyboard hide, pages, views, close/reopen, expiration, focused Enter reread',flush=True)
                elif args.vendor_proxies:
                    with vendor_proxy_origin() as (base,calls):
                        click('Settings');click('Dark');click('Done')
                        assert find('Add many…',(Atspi.Role.COMBO_BOX,)).get_component_iface().grab_focus()
                        linux['owned_window'](app.pid,key=0xff0d)
                        click('From another anti-detect…',(Atspi.Role.LIST_ITEM,Atspi.Role.MENU_ITEM))
                        assert find('From',(Atspi.Role.COMBO_BOX,)).get_action_iface().do_action(0)
                        click('AdsPower',(Atspi.Role.LIST_ITEM,Atspi.Role.MENU_ITEM))
                        entry=find('API address',(Atspi.Role.ENTRY,))
                        linux['type_input'](app.pid,entry,base)
                        assert Atspi.Text.get_text(entry,0,-1)==base,'The native API address input retains the typed value'
                        click('Show profiles');find('Bring over 6',(Atspi.Role.PUSH_BUTTON,))
                        preview=[Atspi.Text.get_text(text,0,-1) for node in nodes() if node.get_state_set().contains(Atspi.StateType.SHOWING) and (text:=node.get_text_iface())]
                        assert all(not any(secret in value for secret in ['ACCOUNT-session-','CSV_PROXY_SECRET','CSV_CHANGED_SECRET']) for value in preview),'Native migration preview never exposes session credentials'
                        click('Bring over 6');find('6 of 6 profiles brought over.',contains=True)
                        for width,height in [(900,560),(1280,800)]:
                            linux['capture_window'](app.pid,width,height,Path('dist-win')/f'vendor-proxy-linux-result-dark-{width}.png')
                        control=find('Close',(Atspi.Role.PUSH_BUTTON,));assert control.get_component_iface().grab_focus()
                        linux['owned_window'](app.pid,key=0xff0d)
                        bindings=proxy_identity_readback(agent,original,'Migration');assert_vendor_proxy_calls(calls)
                        row=find('Migration Existing',(Atspi.Role.CHECK_BOX,))
                        while row.get_role()!=Atspi.Role.TABLE_ROW:
                            row=row.get_parent()
                            assert row is not None,'Imported profile owns its table row'
                        queue=[row];edit=None
                        while queue:
                            node=queue.pop(0)
                            if node.get_role()==Atspi.Role.PUSH_BUTTON and node.get_name()=='Edit':
                                edit=node;break
                            queue.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
                        assert edit is not None and edit.get_action_iface().do_action(0)
                        click('Proxy',(Atspi.Role.PAGE_TAB,))
                        region=find('Exit country / region',(Atspi.Role.COMBO_BOX,))
                        assert region.get_component_iface().grab_focus()
                        linux['owned_window'](app.pid,key=0xff0d)
                        wait(lambda:region.get_state_set().contains(Atspi.StateType.EXPANDED),'Native region menu expanded',5)
                        linux['owned_window'](app.pid,key=0xff1b)
                        wait(lambda:not region.get_state_set().contains(Atspi.StateType.EXPANDED),'Escape closes only the region menu',5)
                        find('Edit profile',(Atspi.Role.HEADING,))
                        saved=find('Saved',(Atspi.Role.COMBO_BOX,))
                        assert saved.get_component_iface().grab_focus()
                        linux['owned_window'](app.pid,key=0xff0d)
                        find('Name, country, protocol or address…',(Atspi.Role.ENTRY,Atspi.Role.COMBO_BOX))
                        linux['owned_window'](app.pid,key=0xff1b)
                        wait(lambda:saved.get_state_set().contains(Atspi.StateType.FOCUSED),'Search menu Escape restores native selector focus',5)
                        find('Edit profile',(Atspi.Role.HEADING,))
                        linux['owned_window'](app.pid,key=0xff1b)
                        wait(lambda:not any(n.get_role()==Atspi.Role.DIALOG for n in nodes()),'Second Escape closes the profile dialog',5)
                        assert proxy_identity_readback(agent,original,'Migration')==bindings
                        print('PROFILE_MENU_GTK_ESCAPE: PASS region/search menu close independently, focus restored, second Escape closes parent, saved data unchanged',flush=True)
                        for theme,label in [('dark','Dark'),('light','Light')]:
                            click('Settings');click(label);click('Done')
                            for width,height in [(900,560),(1280,800)]:
                                linux['capture_window'](app.pid,width,height,Path('dist-win')/f'vendor-proxy-linux-{theme}-{width}.png')
                        linux['owned_window'](app.pid,close=True);app.wait(timeout=12)
                        agent.stop();agent.start()
                        assert proxy_identity_readback(agent,original,'Migration')==bindings
                        print('VENDOR_PROXY_LINUX_NATIVE: PASS ordinary GTK source/API/preview/migration/receipt/keyboard flow; six exact bindings/four identities/three new proxies; originals/encryption/restart retained; no browser/provider traffic',flush=True)
                else:
                    if getattr(args,'xlsx',False):
                        assert find('XLSX workspace',(Atspi.Role.PUSH_BUTTON,),contains=True).get_action_iface().do_action(0)
                        assert find('XLSX imported',(Atspi.Role.PUSH_BUTTON,),contains=True).get_action_iface().do_action(0)
                    assert find('Add many…',(Atspi.Role.COMBO_BOX,)).get_component_iface().grab_focus()
                    linux['owned_window'](app.pid,key=0xff0d)
                    click('Import CSV…',(Atspi.Role.LIST_ITEM,Atspi.Role.MENU_ITEM))
                    if getattr(args,'xlsx',False):
                        group=find('Group for new environments',(Atspi.Role.COMBO_BOX,))
                        assert group.get_component_iface().grab_focus()
                        linux['owned_window'](app.pid,key=0xff54)
                        workbook_fixture(home)
                        def choose(filename):
                            click('Choose a file…')
                            dialog=wait(lambda:next((n for n in chooser_nodes() if n.get_role()==Atspi.Role.FILE_CHOOSER),None),'Actual GTK file chooser',15)
                            title=dialog.get_name()
                            chooser_pid=dialog.get_process_id()
                            linux['owned_window'](chooser_pid,key=ord('l'),modifiers=(0xffe3,),title=title)
                            def location():
                                return next((n for n in chooser_nodes() if n.get_process_id()==chooser_pid and n.get_editable_text_iface() and n.get_text_iface() and n.get_state_set().contains(Atspi.StateType.EDITABLE) and n.get_state_set().contains(Atspi.StateType.SHOWING)),None)
                            try:entry=wait(location,'Actual native file location',10)
                            except AssertionError:
                                print('GTK_CHOOSER_PIDS',app.pid,chooser_pid,title,flush=True)
                                print('GTK_CHOOSER_CONTROLS',[(n.get_process_id(),n.get_role_name(),n.get_name(),n.get_state_set().get_states()) for n in chooser_nodes() if n.get_role() in (Atspi.Role.ENTRY,Atspi.Role.TEXT,Atspi.Role.PUSH_BUTTON,Atspi.Role.COMBO_BOX,Atspi.Role.PANEL,Atspi.Role.DIALOG)],flush=True)
                                linux['capture_window'](chooser_pid,1280,800,Path('dist-win/xlsx-linux-chooser-failed.png'))
                                raise
                            linux['type_input'](chooser_pid,entry,str(home/filename),window_title=title)
                            linux['owned_window'](chooser_pid,key=0xff0d,title=title)
                            def open_button():
                                for node in chooser_nodes():
                                    try:
                                        if (node.get_process_id()==chooser_pid and node.get_role()==Atspi.Role.PUSH_BUTTON
                                            and node.get_name().strip()=='Open'
                                            and node.get_state_set().contains(Atspi.StateType.SHOWING)
                                            and node.get_state_set().contains(Atspi.StateType.SENSITIVE)):return node
                                    except GLib.GError as error:
                                        if error.domain!='atspi_error':raise
                            button=wait(open_button,'Selected file in the actual GTK chooser',10)
                            assert button.get_action_iface().do_action(0),'GTK Open accepts the selected workbook'
                            def chooser_showing():
                                for node in chooser_nodes():
                                    try:
                                        if (node.get_process_id()==chooser_pid and node.get_role()==Atspi.Role.FILE_CHOOSER
                                            and node.get_state_set().contains(Atspi.StateType.SHOWING)):return True
                                    except GLib.GError as error:
                                        if error.domain!='atspi_error':raise
                                return False
                            wait(lambda:not chooser_showing(),'Actual GTK file chooser closes after Open',10)
                        choose('profiles.xlsx')
                        find('Worksheet',(Atspi.Role.COMBO_BOX,))
                        def select_sheet(label):
                            control=find('Worksheet',(Atspi.Role.COMBO_BOX,));assert control.get_component_iface().grab_focus()
                            linux['owned_window'](app.pid,key=0xff0d)
                            click(label,(Atspi.Role.LIST_ITEM,Atspi.Role.MENU_ITEM))
                        select_sheet('Empty · 0');assert not find('Create 0').get_state_set().contains(Atspi.StateType.SENSITIVE)
                        select_sheet('Import selected · 3');find('Create 2')
                        for filename,error in [('formula.xlsx','This workbook contains formulas.'),('damaged.xlsx','This file is not a readable XLSX workbook.'),('large.xlsx','This workbook exceeds the import limits:')]:
                            choose(filename);find(error,contains=True);find('Create 2')
                        choose('profiles.xlsx');select_sheet('Import selected · 3')
                        click('Create 2');find('2 profiles created.',contains=True);click('Close')
                        saved=workbook_readback(agent,original)
                        linux['owned_window'](app.pid,close=True);app.wait(timeout=12)
                        agent.stop();agent.start();assert workbook_readback(agent,original)==saved
                        print('XLSX_LINUX_NATIVE: PASS actual GTK file chooser/worksheet/empty/error/reselect/create/close; two exact profiles, proxy isolation, unicode notes and independent seeds survive restart; no provider traffic',flush=True)
                    else:
                        text='\n'.join(['name,proxy',
                            'CSV Existing,http://ACCOUNT-session-A:CSV_PROXY_SECRET@GATEWAY.INVALID:1080',
                            'CSV Session B,http://ACCOUNT-session-B:CSV_PROXY_SECRET@gateway.invalid:1080',
                            'CSV B repeat,http://ACCOUNT-session-%42:CSV_PROXY_SECRET@gateway.invalid:1080',
                            'CSV Password,http://ACCOUNT-session-A:CSV_CHANGED_SECRET@gateway.invalid:1080',
                            'CSV Protocol,socks5://ACCOUNT-session-A:CSV_PROXY_SECRET@gateway.invalid:1080',
                            'CSV Named,Saved A','CSV Ambiguous,Repeated label',
                            'CSV Invalid,http://CSV_PRIVATE_INPUT_SECRET@bad host:99999'])
                        linux['type_input'](app.pid,find('CSV',(Atspi.Role.ENTRY,Atspi.Role.TEXT)),text)
                        preview=[]
                        for node in nodes():
                            if node.get_role()!=Atspi.Role.TABLE_CELL:continue
                            preview.append(node.get_name())
                            if value:=node.get_text_iface():preview.append(Atspi.Text.get_text(value,0,-1))
                        assert sum('••••••' in value for value in preview)>=5,'All five proxy preview cells are masked'
                        assert all(not any(secret in value for secret in ['CSV_PROXY_SECRET','CSV_CHANGED_SECRET','ACCOUNT-session-']) for value in preview),'Native GTK preview excludes proxy secrets'
                        click('Create 8');find('6 profiles created.',contains=True);find('Several saved proxies share this name.',contains=True)
                        control=find('Close',(Atspi.Role.PUSH_BUTTON,));assert control.get_component_iface().grab_focus()
                        linux['owned_window'](app.pid,key=0xff0d)
                        bindings=proxy_identity_readback(agent,original)
                        for theme,label in [('dark','Dark'),('light','Light')]:
                            click('Settings');click(label);click('Done')
                            for width,height in [(900,560),(1280,800)]:
                                linux['capture_window'](app.pid,width,height,Path('dist-win')/f'csv-proxy-linux-{theme}-{width}.png')
                                heights=[node.get_component_iface().get_extents(Atspi.CoordType.SCREEN).height
                                    for node in nodes() if node.get_role()==Atspi.Role.TABLE_ROW]
                                assert heights and max(heights)<=100, f'Compact proxy rows at {width}px: {heights}'
                        linux['owned_window'](app.pid,close=True);app.wait(timeout=12)
                        agent.stop();agent.start()
                        assert proxy_identity_readback(agent,original)==bindings
                        print('CSV_PROXY_LINUX_NATIVE: PASS actual GTK paste/preview/create/errors/keyboard close; six exact bindings/two failures; credentials encrypted; no provider browser; restart readback; dark/light900/1280',flush=True)
        finally:agent.stop()
    assert not home.exists()
    scenario='ACTIVITY' if args.activity else 'VENDOR_PROXY' if args.vendor_proxies else 'XLSX' if args.xlsx else 'CSV_PROXY'
    print(scenario+'_LINUX_CLEANUP: PASS owned native/Agent and writable data reclaimed',flush=True)


def verify_activity_gtk_zoom(app, home, linux, find, click, wait):
    import gi
    gi.require_version('Gdk', '3.0')
    from gi.repository import Atspi, Gdk

    opener = find('Websites & data', (Atspi.Role.PUSH_BUTTON,))
    doc = opener
    while doc and doc.get_role() != Atspi.Role.DOCUMENT_WEB:
        doc = doc.get_parent()
    assert doc, 'The private desktop exposes its WebKit document'
    sequence = 0

    def key(symbol, count=1, modifiers=()):
        for _ in range(count):
            linux['owned_window'](app.pid, key=symbol, modifiers=modifiers)

    def sample(symbol):
        nonlocal sequence
        sequence += 1
        key(symbol)

        def observe():
            doc.clear_cache()
            title = doc.get_name()
            if title.startswith('Fury visual '):
                report = json.loads(title.removeprefix('Fury visual '))
                if report['seq'] == sequence:
                    return report

        report = wait(observe, f'GTK website records visual sample {sequence}', 6)
        assert 'error' not in report, report
        return report

    for width,height in ((900,560),(1280,800)):
        linux['capture_window'](app.pid, width, height, home/'activity-zoom.png')
        for theme in ('Dark', 'Light'):
            click('Settings'); click(theme); click('Done')
            for zoom in (1.5, 2, 1):
                setup = sample(Gdk.KEY_F8)
                assert setup['zoom'] == zoom, setup
                if sequence == 1:
                    assert setup['entry'].startswith('/assets/index-'), setup
                    print(f"ACTIVITY_GTK_LOADED_ENTRY: PASS {setup['entry']}", flush=True)

                minimum = [float('inf')]*3

                def focused(label, rows=None, revealed=0, table=False):
                    state = sample(Gdk.KEY_F9)
                    assert state['label'] == label and state['tableFocused'] == table, (label, state)
                    assert state['visibleFocus'] and state['viewport'] == [width,height], state
                    assert state['theme'] == theme.lower() and state['zoom'] == zoom, state
                    if rows is not None:
                        assert (state['rows'],state['revealed']) == (rows,revealed), state
                    for index, field in enumerate(('textContrast','boundaryContrast','focusContrast')):
                        minimum[index] = min(minimum[index],state[field])
                    return state

                opener = find('Websites & data', (Atspi.Role.PUSH_BUTTON,))
                assert opener.get_component_iface().grab_focus()
                key(Gdk.KEY_Return)
                key(Gdk.KEY_Tab, 3)
                focused('Visited websites')
                key(Gdk.KEY_Return)
                key(Gdk.KEY_Tab, 2)
                focused('Time range')
                key(Gdk.KEY_Tab)
                focused('Read website records')
                key(Gdk.KEY_Return)
                find('Read again', enabled=True, scroll=False)
                focused('Read again')
                key(Gdk.KEY_Tab, 2)
                focused('Retained visits')
                key(Gdk.KEY_Return)
                find('Show full addresses', enabled=True, scroll=False)
                key(Gdk.KEY_Tab, 2)
                focused('Show full addresses', 100)
                key(Gdk.KEY_Return)
                find('Hide full addresses', enabled=True, scroll=False)
                focused('Hide full addresses', 100, revealed=100)
                key(Gdk.KEY_Return)
                focused('Show full addresses', 100)
                key(Gdk.KEY_Tab)
                for edge in (Gdk.KEY_End,Gdk.KEY_Home,Gdk.KEY_End):
                    key(edge)
                    top, visible, total = focused('Retained visits',100,table=True)['tableScroll']
                    assert total > visible and (total-top-visible if edge == Gdk.KEY_End else top) <= 2, (edge,top,visible,total)
                key(Gdk.KEY_Tab)
                focused('Next page', 100)
                key(Gdk.KEY_Return)
                find('Previous page', enabled=True, scroll=False)
                assert focused('Previous page', 40)['tableScroll'][0] == 0
                key(Gdk.KEY_Return)
                find('Next page', enabled=True, scroll=False)
                focused('Next page', 100)
                key(Gdk.KEY_Tab)
                focused('Close')
                key(Gdk.KEY_Tab, modifiers=(Gdk.KEY_Shift_L,))
                focused('Next page', 100)
                key(Gdk.KEY_Tab)
                key(Gdk.KEY_Return)
                wait(lambda: opener.get_state_set().contains(Atspi.StateType.FOCUSED),
                     'Closing website records restores the launch control', 6)
                text,boundary,focus = minimum
                print(f'ACTIVITY_GTK_KEYBOARD_ZOOM: PASS {width}x{height} {theme.lower()} {zoom*100:g}% '
                      f'contrast text={text:.2f} boundary={boundary:.2f} focus={focus:.2f}', flush=True)


def history_profile(home,agent,persona,name):
    """Seed only this new profile's history. No running browser or real URLs."""
    profile=agent.call('profiles.upsert',dict(id='',project_id=None,name=name,notes='',tags=[],status='new',
        persona_id=persona,fp_seed=19,proxy_id=None,timezone='Etc/UTC',languages=['en'],start_urls=[],overrides={},
        allow_no_proxy=False,last_opened_at=None))['id']
    history=home/'profiles'/profile/'Default'/'History'
    history.parent.mkdir(parents=True,exist_ok=True)
    assert not history.exists()
    with contextlib.closing(sqlite3.connect(history)) as db,db:
        db.execute('CREATE TABLE urls(id INTEGER PRIMARY KEY,url TEXT)')
        db.execute('CREATE TABLE visits(id INTEGER PRIMARY KEY,url INTEGER,visit_time INTEGER)')
    return profile,history


def verify_history_scale(home, agent, persona):
    profile, history = history_profile(home, agent, persona, 'Scale visits')
    hosts = ['例子.测试', *(f'site-{i}.invalid' for i in range(1, 20))]
    now = time.time_ns() // 1000 + 11_644_473_600_000_000
    wal = Path(str(history) + '-wal')

    def request(action, *, error=None, **fields):
        return agent.call('profile.sites', dict(id=profile, request=dict(action=action, **fields)),
                          error=error is not None, code=error)

    with contextlib.closing(sqlite3.connect(history)) as db:
        assert db.execute('PRAGMA journal_mode=WAL').fetchone()[0] == 'wal'
        db.execute('PRAGMA wal_autocheckpoint=0')
        with db:
            db.executemany('INSERT INTO urls VALUES (?,?)', (
                (i, f'https://{hosts[i % len(hosts)]}/p/{i}?q=PRIVATE#SECRET') for i in range(1000)))
            db.execute("""WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<100000)
                          INSERT INTO visits SELECT n, n%1000, ?-(n/250)*1000 FROM seq""", (now,))
        before = history.read_bytes(), wal.read_bytes()
        assert before[1]
        read_id = str(uuid.uuid4())
        with ThreadPoolExecutor(max_workers=1) as pool:
            reading = pool.submit(request, 'read', request_id=read_id, error='activity.cancelled')
            deadline = time.monotonic() + 10
            while not reading.done() and time.monotonic() < deadline:
                if request('cancel', request_id=read_id)['cancel_requested']:
                    break
                time.sleep(.01)
            else:
                raise AssertionError('No active read to cancel')
            reading.result(timeout=10)

        durations = []
        live = []
        for index in range(20):
            request_id = str(uuid.uuid4())
            start = time.perf_counter()
            first = request('read', request_id=request_id)
            durations.append(round((time.perf_counter() - start) * 1000))
            assert first['retained_visits'] == 100_000 and first['total'] == len(hosts)
            assert all(row['retained_visits'] == 5000 for row in first['items'])
            assert 'xn--fsqu00a.xn--0zwm56d' in {row['key'] for row in first['items']}
            if index < 16:
                request('close', snapshot=first['snapshot'])
            else:
                live.append(first['snapshot'])
        request('read', request_id=str(uuid.uuid4()), error='activity.snapshotLimit')
        # The first timestamp has 249 ties. Check the page boundary and last row.
        for offset, expected in [(0, [249, 248]), (248, [1, 499]), (99_999, [100_000])]:
            page = request('page', snapshot=live[0], kind='visits', offset=offset, limit=2)
            assert [int(row['id']) for row in page['items']] == expected
            assert all('?' not in row['url'] and '#' not in row['url'] for row in page['items'])
        for snapshot in live:
            request('close', snapshot=snapshot)
        request('page', snapshot=live[0], kind='visits', error='activity.snapshotExpired')
        assert before == (history.read_bytes(), wal.read_bytes())
        assert not agent.call('status')['running']
    print(f'ACTIVITY_IPC_100K: PASS WAL, IDN, ties, cancel, 4 slots, close, unchanged DB/WAL. '
          f'ms first={durations[0]} p50={sorted(durations)[9]} p95={sorted(durations)[18]} max={max(durations)} n=20', flush=True)


def retained_address(index):
    path = '/'+'longpath'*26 if index in (0,139) else ''
    return f'https://check.invalid/native-{index}{path}'


def retained_history(home,agent,persona):
    verify_history_scale(home, agent, persona)
    profile,history=history_profile(home,agent,persona,'History fixture')
    now=time.time_ns()//1000+11_644_473_600_000_000
    with contextlib.closing(sqlite3.connect(history)) as db,db:
        db.executemany('INSERT INTO urls VALUES (?,?)',((i,retained_address(i)+'?q=PRIVATE#SECRET') for i in range(140)))
        db.execute('INSERT INTO visits SELECT id,id,?-id*1000000 FROM urls',(now,))
    return profile,history


def seed_scale(home, count, template_id):
    with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
        columns=[r[1] for r in db.execute('PRAGMA table_info(profiles)')]
        template=db.execute('SELECT * FROM profiles WHERE id=?',(template_id,)).fetchone()
        before=db.execute("SELECT count(*) FROM profiles WHERE name LIKE 'Scale %'").fetchone()[0]
        sql='INSERT INTO profiles ('+','.join(columns)+') VALUES ('+','.join('?' for _ in columns)+')'
        rows=[]
        for i in range(before,count):
            row=list(template)
            for key,value in [('id',str(uuid.uuid4())),('name',f'Scale {i:05}'),('fp_seed',i+5000),('notes','Scale fixture'),('status','new'),('tags','[]')]:row[columns.index(key)]=value
            rows.append(row)
        db.executemany(sql,rows);db.commit()

@contextlib.contextmanager
def group_scale(agent,home,project,template_id):
    snapshot=agent.call('profileGroups.list',dict(project_id=project))
    # Populate the small group catalog before inserting the 10k rows.
    for index in range(100):
        change=dict(action='create',name=f'Scale group {index:03}')
        snapshot=agent.call('profileGroups.edit',dict(project_id=project,edit=dict(expected_revision=snapshot['revision'],change=change)))
    seed_scale(home,10000,template_id)
    with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
        rows=db.execute('SELECT id FROM profiles WHERE project_id=? ORDER BY name',(project,)).fetchall()
        assert len(rows)==10000
        db.executemany('UPDATE profile_group_members SET group_id=?,rank=? WHERE profile_id=?',
                       [(snapshot['groups'][i//1000]['id'],(1000-i%1000)*1024,row[0]) for i,row in enumerate(rows)])
        db.commit()
        def membership():
            return db.execute('SELECT profile_id,group_id FROM profile_group_members ORDER BY profile_id').fetchall()
        original=membership()
        original_profiles=db.execute('SELECT * FROM profiles ORDER BY id').fetchall()
        assert len(original)==10000
        yield
        assert membership()==original,'Every measured move was restored'
        assert db.execute('SELECT * FROM profiles ORDER BY id').fetchall()==original_profiles,'Profile identity and annotations stay unchanged'


DESKTOP = Path(__file__).resolve().parents[1] / 'desktop'


def build_workspace_ui(output, node='node'):
    subprocess.run([node,'node_modules/vite/bin/vite.js','build','--outDir',str(output),'--logLevel','error'],cwd=DESKTOP,check=True)


def serve_workspace_ui(output,serve):
    """Serve only the isolated production build to the debug Tauri window."""
    build_workspace_ui(output)
    shutil.copyfile(DESKTOP/'src-tauri/icons/icon.ico',output/'favicon.ico')
    class Static(http.server.SimpleHTTPRequestHandler):
        def __init__(self,*args,**kwargs):
            super().__init__(*args,directory=str(output),**kwargs)
        def end_headers(self):
            self.send_header('Cache-Control','no-store')
            super().end_headers()
        def log_request(self,code='-',size='-'):
            if str(code)!='200':super().log_request(code,size)
    return serve(http.server.ThreadingHTTPServer(('127.0.0.1',5273),Static))


def run(args):
    if args.core:assert args.core.is_file(),f'Actual browser executable required: {args.core}'
    helper=runpy.run_path(str(Path(__file__).with_name('verify-front-proxy.py')))
    resize=runpy.run_path(str(Path(__file__).with_name('verify-proxy-session.py')))['window_size']
    with helper['fixture_home']('fury-profile-workspace-') as temp, contextlib.ExitStack() as stack:
        home=Path(temp);agent=helper['Agent'](args.agent.resolve(),args.core.resolve() if args.core else home/'missing-core.exe',home);app=None;log=None
        agent.env.pop('FURY_SOCKET',None)
        if args.build_ui:
            stack.enter_context(serve_workspace_ui(home/'build',helper['serve']))
        def start():
            nonlocal app,log
            env={**agent.env,'FURY_AGENT':str(args.agent.resolve()),'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9331','WEBVIEW2_USER_DATA_FOLDER':str(home/'webview')}
            with socket.socket() as s:s.bind(('127.0.0.1',9331))
            log=(home/'desktop.log').open('ab')
            app=subprocess.Popen([str(args.desktop.resolve())],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
            end=time.monotonic()+25
            while time.monotonic()<end:
                assert app.poll() is None,'Close other Fury management windows before the single-instance fixture'
                try:
                    with urllib.request.urlopen('http://127.0.0.1:9331/json/version',timeout=1):break
                except OSError:time.sleep(.2)
            else:raise AssertionError('Fixture native WebView readiness')
            resize(app.pid,1280,800)
        def close():
            nonlocal app,log
            # Detach this launch before cleanup. The outer finally can run again
            # after a failed restart, but must never reclaim the previous PID.
            with contextlib.ExitStack() as cleanup:
                cleanup.callback(agent.stop)
                if log is not None:
                    cleanup.callback(log.close)
                if app is not None:
                    cleanup.callback(helper['close_windows_desktop'],app,home/'webview')
                app=log=None
                # A failed UI assertion can leave a fixture browser open.
                if agent.process and agent.process.poll() is None:
                    with contextlib.suppress(Exception):
                        for profile in agent.call('status')['running']:
                            agent.call('profile.stop',dict(id=profile))
        def ui(mode, *options, verifier='verify-profile-workspace-ui.mjs', timeout=150):
            env=None
            if args.build_ui:env={**agent.env,'FURY_WORKSPACE_INDEX':str(home/'build/index.html')}
            result=subprocess.run(['node',str(Path(__file__).resolve().with_name(verifier)),'http://127.0.0.1:9331',mode,*options],
                                  timeout=timeout,cwd=home if args.build_ui else None,env=env)
            assert result.returncode==0,f'Native workspace {mode} acceptance'
        try:
            agent.start();persona=next(p['id'] for p in agent.call('personas.list') if p['os'].startswith('Windows '))
            if getattr(args,'activity',False):
                profile,history=retained_history(home,agent,persona)
                original=history.read_bytes()
                (home/'dist-win').mkdir()
                start()
                for width,height in [(900,560),(1280,800)]:
                    resize(app.pid,width,height)
                    ui(profile,str(width),'--retained-only',verifier='verify-activity-panel.mjs',timeout=210)
                    assert not agent.call('status')['running']
                close()
                assert history.read_bytes()==original
                print('ACTIVITY_SQLITE: PASS 140 synthetic visits, source bytes unchanged, no running profile',flush=True)
                return
            if getattr(args,'vendor_proxies',False):
                original=proxy_identity_fixture(agent)
                with vendor_proxy_origin() as (base,calls):
                    start()
                    try:ui('vendor-proxies',base)
                    except AssertionError:
                        with contextlib.suppress(Exception):
                            print('VENDOR_PROXY_BINDING_DIAGNOSTIC',json.dumps({
                                'existing_id':next(id for id,p in original.items() if p['name']=='Saved A'),
                                'bindings':{p['name']:p['proxy_id'] for p in agent.call('profiles.list')},
                                'proxy_count':len(agent.call('proxies.list'))}),flush=True)
                        raise
                    bindings=proxy_identity_readback(agent,original,'Migration')
                    assert_vendor_proxy_calls(calls)
                    for width,height in [(900,560),(1280,800)]:
                        resize(app.pid,width,height)
                        for theme in ['dark','light']:ui('vendor-proxies-layout',theme)
                    close();agent.start()
                    assert proxy_identity_readback(agent,original,'Migration')==bindings
                print('VENDOR_PROXY_WINDOWS_NATIVE: PASS six exact migration bindings; four protocol/session identities; existing/same-batch duplicates reused; three new proxies; originals/encryption/restart retained; no browser/provider traffic',flush=True)
                return
            if getattr(args,'xlsx',False):
                original=proxy_identity_fixture(agent);workbook_fixture(home);workbook_scope(agent)
                start();ui('xlsx',str(home))
                saved=workbook_readback(agent,original)
                close();agent.start();assert workbook_readback(agent,original)==saved
                print('XLSX_WINDOWS_NATIVE: PASS actual file input/native parser/worksheet/error/recovery/column preview/create; exact proxy/notes/tags/seed and originals retained, restart readback; no provider traffic',flush=True)
                return
            if args.csv_proxies:
                original=proxy_identity_fixture(agent)
                start();ui('csv-proxies')
                bindings=proxy_identity_readback(agent,original)
                for width,height in [(900,560),(1280,800)]:
                    resize(app.pid,width,height)
                    for theme in ['dark','light']:ui('csv-proxies-layout',theme)
                close();agent.start()
                assert proxy_identity_readback(agent,original)==bindings
                print('CSV_PROXY_IDENTITY_NATIVE: PASS six ordinary CSV creations; same gateway/different account/password/protocol isolated; exact duplicates and named proxy reuse; ambiguous name and invalid row fail without creation; originals retained/encrypted; restart readback; no provider traffic',flush=True)
                return
            if args.continuity or args.switching:
                project=agent.call('projects.create',dict(name='Continuity workspace',notes=''))['id']
                for index,name in enumerate(['Continuity Alpha','Continuity Beta','Continuity refused']):
                    agent.call('profiles.upsert',dict(id='',project_id=project,name=name,notes='Retained continuity note',tags=['continuity'],status='new',persona_id=persona,fp_seed=71+index,
                        proxy_id=None,timezone='Etc/UTC',languages=['en'],start_urls=['about:blank'],overrides={},allow_no_proxy=index<2,last_opened_at=None))
                snapshot=agent.call('profileGroups.list',dict(project_id=project))
                snapshot=agent.call('profileGroups.edit',dict(project_id=project,edit=dict(expected_revision=snapshot['revision'],change=dict(action='create',name='Continuity layout'))))
                alpha=next(p for p in agent.call('profiles.list') if p['name']=='Continuity Alpha')
                agent.call('profileGroups.edit',dict(project_id=project,edit=dict(expected_revision=snapshot['revision'],change=dict(action='assign',profile_ids=[alpha['id']],group_id=snapshot['groups'][0]['id']))))
                original={p['id']:(p['notes'],p['fp_seed'],p['persona_id']) for p in agent.call('profiles.list')}
                class Check(http.server.BaseHTTPRequestHandler):
                    def do_GET(self):
                        if self.path=='/foreground':
                            user=ctypes.WinDLL('user32',use_last_error=True);user.GetForegroundWindow.restype=ctypes.c_void_p
                            user.GetWindowThreadProcessId.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_ulong)]
                            window=user.GetForegroundWindow();pid=ctypes.c_ulong();user.GetWindowThreadProcessId(window,ctypes.byref(pid))
                            body=json.dumps(dict(pid=pid.value,window=window)).encode()
                        elif self.path.startswith('/click?') or self.path=='/enter':
                            user=ctypes.WinDLL('user32',use_last_error=True)
                            if self.path=='/enter':user.keybd_event(13,0,0,0);user.keybd_event(13,0,2,0)
                            else:
                                point=urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query)
                                click=runpy.run_path(str(Path(__file__).with_name('verify-proxy-session.py')))['native_click']
                                body=json.dumps(click(app.pid,*(float(point[key][0]) for key in ['x','y','width','height']))).encode()
                            if self.path=='/enter':body=b'{}'
                        elif self.path=='/manager':
                            user=ctypes.WinDLL('user32',use_last_error=True)
                            # Only the task-owned native manager title/toolbar.
                            # Verification input is distinct from production activation.
                            class Rect(ctypes.Structure):_fields_=[('left',ctypes.c_long),('top',ctypes.c_long),('right',ctypes.c_long),('bottom',ctypes.c_long)]
                            handles=[];callback=ctypes.WINFUNCTYPE(ctypes.c_int,ctypes.c_void_p,ctypes.c_ssize_t)
                            user.GetWindowThreadProcessId.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_ulong)]
                            user.GetWindowRect.argtypes=[ctypes.c_void_p,ctypes.POINTER(Rect)];user.IsWindowVisible.argtypes=[ctypes.c_void_p]
                            user.SetThreadDpiAwarenessContext.argtypes=[ctypes.c_void_p];user.SetThreadDpiAwarenessContext.restype=ctypes.c_void_p
                            user.GetForegroundWindow.restype=ctypes.c_void_p
                            user.SetWindowPos.argtypes=[ctypes.c_void_p,ctypes.c_void_p,ctypes.c_int,ctypes.c_int,ctypes.c_int,ctypes.c_int,ctypes.c_uint]
                            user.SetForegroundWindow.argtypes=[ctypes.c_void_p];user.ShowWindow.argtypes=[ctypes.c_void_p,ctypes.c_int]
                            def visit(hwnd,_):
                                pid=ctypes.c_ulong();user.GetWindowThreadProcessId(hwnd,ctypes.byref(pid))
                                rect=Rect();user.GetWindowRect(hwnd,ctypes.byref(rect))
                                if app and pid.value==app.pid and user.IsWindowVisible(hwnd) and rect.right-rect.left>200 and rect.bottom-rect.top>150:handles.append(hwnd)
                                return 1
                            user.EnumWindows(callback(visit),0)
                            assert handles,'Task-owned management window exists'
                            prior=user.SetThreadDpiAwarenessContext(ctypes.c_void_p(-4))
                            try:
                                user.ShowWindow(handles[0],9)
                                # Place only this fixture's manager in the
                                # exposed screen corner before actual input.
                                user.SetWindowPos(handles[0],None,30,30,0,0,0x11)
                                rect=Rect();user.GetWindowRect(handles[0],ctypes.byref(rect))
                                positioned=user.SetCursorPos(rect.left+80,rect.top+80);user.mouse_event(2,0,0,0,0);user.mouse_event(4,0,0,0,0)
                                user.SetForegroundWindow(handles[0])
                                time.sleep(.1);pid=ctypes.c_ulong();user.GetWindowThreadProcessId(user.GetForegroundWindow(),ctypes.byref(pid))
                                if pid.value!=app.pid:
                                    text=subprocess.check_output(['powershell','-NoProfile','-Command','Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name | ConvertTo-Json -Compress'],text=True,creationflags=subprocess.CREATE_NO_WINDOW)
                                    processes={p['ProcessId']:p for p in json.loads(text)};current=pid.value;seen=set()
                                    while current in processes and current not in seen and current!=app.pid:
                                        seen.add(current);current=processes[current]['ParentProcessId']
                                    assert current==app.pid,dict(reason='Actual manager click',actual=pid.value,metadata=processes.get(pid.value),expected=app.pid,positioned=positioned,rect=[rect.left,rect.top,rect.right,rect.bottom])
                                    print('NATIVE_MANAGER_WEBVIEW_INPUT: PASS (foreground belongs to this manager process tree)',flush=True)
                                body=json.dumps(dict(pid=pid.value)).encode()
                            finally:user.SetThreadDpiAwarenessContext(prior)
                        else:body=json.dumps(dict(ip='203.0.113.10',country='US',timezone='America/New_York',city='Fixture')).encode()
                        self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(body)
                    def log_message(self,*args):pass
                checker=http.server.ThreadingHTTPServer(('127.0.0.1',0),Check);thread=threading.Thread(target=checker.serve_forever,daemon=True);thread.start()
                try:
                    agent.stop();agent.env['FURY_IP_CHECK']=f'http://127.0.0.1:{checker.server_address[1]}/json';agent.start()
                    start()
                    if args.switching:
                        ui('switching',f'http://127.0.0.1:{checker.server_address[1]}');resize(app.pid,900,560);ui('switching-minimum')
                    else:ui('continuity');resize(app.pid,900,560);ui('continuity-minimum')
                    close();agent.start();start();ui('switching-restart' if args.switching else 'continuity-restart')
                    assert original=={p['id']:(p['notes'],p['fp_seed'],p['persona_id']) for p in agent.call('profiles.list')}
                    assert all(not p['running'] for p in agent.call('profiles.list'))
                    print('WORKSPACE_CONTINUITY_RUNTIME: PASS (actual local browser success/refusal; recent references/layout/restart; exact group recovery; original identities retained)',flush=True)
                finally:checker.shutdown();checker.server_close();thread.join(timeout=5)
                return
            if args.transfer:
                project=agent.call('projects.create',dict(name='Restore fixture',notes=''))['id']
                proxy=agent.call('proxies.upsert',dict(id='',name='Restore route',kind='http',host='exit.invalid',port=3000,
                    username='fixture-user',password='fixture-secret',last_country=None,last_ip=None,last_timezone=None,
                    last_location=None,rotate_url=None,checker_url=None))['id']
                profile=agent.call('profiles.upsert',dict(id='',project_id=project,name='Restore Alpha',notes='Retained note',tags=['restore'],status='ready',
                    persona_id=persona,fp_seed=741,proxy_id=proxy,timezone='Etc/UTC',languages=['en'],start_urls=[],overrides={},allow_no_proxy=False,last_opened_at=None))['id']
                source=home/'profiles'/profile;source.mkdir(parents=True)
                (source/'fixture-data').write_bytes(b'PRESERVED_BROWSER_DIRECTORY')
                archive=home/'snapshot.fury'
                before_projects={row['id'] for row in agent.call('projects.list')}
                before_proxies={row['id'] for row in agent.call('proxies.list')}
                start();ui('transfer',str(archive))
                assert archive.is_file() and b'fixture-secret' not in archive.read_bytes()
                rows=agent.call('profiles.list');restored=next(row for row in rows if row['id']!=profile)
                assert len(rows)==2 and restored['fp_seed']==741 and restored['notes']=='Retained note'
                assert restored['proxy_id']!=proxy and restored['proxy']['host']=='exit.invalid'
                assert (home/'profiles'/restored['id']/'fixture-data').read_bytes()==b'PRESERVED_BROWSER_DIRECTORY'
                assert (source/'fixture-data').read_bytes()==b'PRESERVED_BROWSER_DIRECTORY'
                after_projects={row['id'] for row in agent.call('projects.list')}
                after_proxies={row['id'] for row in agent.call('proxies.list')}
                assert before_projects<=after_projects and len(after_projects-before_projects)==1,'Successful retry adds exactly one project, retaining the installation default'
                assert before_proxies<=after_proxies and len(after_proxies-before_proxies)==1,'Successful retry adds exactly one remapped proxy'
                close();agent.start()
                assert len(agent.call('profiles.list'))==2
                assert next(row for row in agent.call('proxies.list') if row['id']==restored['proxy_id'])['password']=='fixture-secret'
                with contextlib.closing(sqlite3.connect(home/'fury.db')) as db:
                    assert db.execute('PRAGMA integrity_check').fetchone()[0]=='ok'
                    assert db.execute('SELECT password FROM proxies WHERE id=?',(restored['proxy_id'],)).fetchone()[0].startswith('fury:v1:')
                print('PROJECT_RESTORE_NATIVE: PASS (real masked export/import prompts, wrong-password retry, native IPC, independent proxy-ID remap/browser data/seed/notes, encrypted secrets and restart; not a portable-cookie/full-machine backup claim)')
                return
            ids=[]
            if args.group_creation:
                project=agent.call('projects.create',dict(name='Creation workspace',notes=''))['id']
                class Vendor(http.server.BaseHTTPRequestHandler):
                    calls=[]
                    def log_message(self,*args):pass
                    def do_POST(self):
                        self.rfile.read(int(self.headers.get('Content-Length','0')));Vendor.calls.append(self.path)
                        self.reply(dict(list=[dict(profile_id='fixture-import',name='Imported vendor fixture',user_proxy_config=dict(proxy_type='no_proxy'))],total_pages=1))
                    def do_GET(self):Vendor.calls.append(self.path.split('?')[0]);self.reply(dict(cookies=[]))
                    def reply(self,data):
                        raw=json.dumps(dict(code=0,msg='Success',data=data)).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(raw)));self.end_headers();self.wfile.write(raw)
                vendor=http.server.ThreadingHTTPServer(('127.0.0.1',0),Vendor);thread=threading.Thread(target=vendor.serve_forever,daemon=True);thread.start()
                try:
                    start();ui('groups-creation',f'http://127.0.0.1:{vendor.server_address[1]}')
                    rows=agent.call('profiles.list');snapshot=agent.call('profileGroups.list',dict(project_id=project))
                    assert len(rows)==5 and len({p['fp_seed'] for p in rows})==5
                    assert all(m['group_id']==snapshot['groups'][0]['id'] for m in snapshot['members'])
                    assert Vendor.calls==['/api/v2/browser-profile/list','/api/v2/browser-profile/cookies'],Vendor.calls
                    print('GROUP_CREATION_RUNTIME: PASS (normal single/batch/CSV/vendor creation and automatic grouping; deleted target recovery does not repeat creation; five independent seeds; only explicit local supplier calls)',flush=True)
                finally:vendor.shutdown();vendor.server_close();thread.join(timeout=3)
                return
            scaled=args.group_performance or args.preview_zoom
            if args.groups or scaled:
                project=agent.call('projects.create',dict(name='Group workspace',notes=''))['id']
                names=['Scale 00000'] if scaled else ['Account 10','Account 2','Same name','Same name']
                for index,name in enumerate(names):
                    ids.append(agent.call('profiles.upsert',dict(id='',project_id=project,name=name,notes='Original note',tags=['original'],status='new',persona_id=persona,fp_seed=index+19,
                        proxy=None,proxy_id=None,timezone='Etc/UTC',languages=['en'],start_urls=[],overrides={},allow_no_proxy=False,last_opened_at=None))['id'])
                if scaled:
                    with group_scale(agent,home,project,ids[0]):
                        start()
                        if args.group_performance:ui('groups-performance')
                        for width,height in [(1280,800),(900,560)]:
                            resize(app.pid,width,height)
                            ui('groups-preview',str(width))
                        close()
                    print('GROUP_PERFORMANCE_SQLITE PASS 10000 original memberships retained',flush=True)
                    return
                snapshot=agent.call('profileGroups.list',dict(project_id=project))
                for name in ['Group 10','Group 2']:
                    snapshot=agent.call('profileGroups.edit',dict(project_id=project,edit=dict(expected_revision=snapshot['revision'],change=dict(action='create',name=name))))
                target=snapshot['groups'][0]['id']
                snapshot=agent.call('profileGroups.edit',dict(project_id=project,edit=dict(expected_revision=snapshot['revision'],change=dict(action='assign',profile_ids=list(reversed(ids)),group_id=target))))
                other=agent.call('projects.create',dict(name='Other workspace',notes=''))['id']
                for index,(scope,name) in enumerate([(other,'Overview peer'),(None,'No project peer')]):
                    agent.call('profiles.upsert',dict(id='',project_id=scope,name=name,notes='Original note',tags=['original'],status='new',persona_id=persona,fp_seed=90+index,
                        proxy=None,proxy_id=None,timezone='Etc/UTC',languages=['en'],start_urls=[],overrides={},allow_no_proxy=False,last_opened_at=None))
                original={p['id']:(p['status'],p['tags'],p['notes'],p['fp_seed'],p['persona_id']) for p in agent.call('profiles.list')}
                start();ui('groups');ui('groups-overview');resize(app.pid,900,560);ui('groups-minimum');close()
                agent.start();start();ui('groups-restart')
                assert original=={p['id']:(p['status'],p['tags'],p['notes'],p['fp_seed'],p['persona_id']) for p in agent.call('profiles.list')},'Grouping never changes browser identity or annotations'
                seed_scale(home,10000,ids[0])
                snapshot=agent.call('profileGroups.list',dict(project_id=project));scale_groups=[]
                for index in range(100-len(snapshot['groups'])):
                    name=f'Scale group {index:03}'
                    snapshot=agent.call('profileGroups.edit',dict(project_id=project,edit=dict(expected_revision=snapshot['revision'],change=dict(action='create',name=name))))
                    scale_groups.append(next(g['id'] for g in snapshot['groups'] if g['name']==name))
                scale_ids=[p['id'] for p in agent.call('profiles.list') if p['name'].startswith('Scale ')]
                for index,target in enumerate(scale_groups[:9]):
                    snapshot=agent.call('profileGroups.edit',dict(project_id=project,edit=dict(expected_revision=snapshot['revision'],change=dict(action='assign',profile_ids=scale_ids[index*1000:(index+1)*1000],group_id=target))))
                assert len(snapshot['groups'])==100 and len(snapshot['members'])==10004
                ui('groups-scale')
                print('PROFILE_GROUP_WORKSPACE_RUNTIME: PASS (real native controls/IPC/SQLite; groups CRUD/move/neighbour order/conflict; saved grouping restart; 100 groups/10k single virtual list; original identity/notes retained)',flush=True)
                return
            for name in ['Workspace Alpha','Workspace Beta','Workspace Gamma']:
                body=dict(id='',project_id=None,name=name,notes='Original note',tags=['original'],status='new',persona_id=persona,fp_seed=len(ids)+19,
                    proxy=None,proxy_id=None,timezone='Etc/UTC',languages=['en'],start_urls=[],overrides={},allow_no_proxy=False,last_opened_at=None)
                ids.append(agent.call('profiles.upsert',body)['id'])
            start();ui('main')
            original={p['id']:(p['status'],p['tags'],p['notes'],p['fp_seed'],p['persona_id']) for p in agent.call('profiles.list')}
            assert all(v[:3]==('new',['original'],'Original note') for v in original.values()),'Undo restored every annotation'
            resize(app.pid,900,560);ui('minimum');close()
            agent.start();start();ui('restart')
            assert original=={p['id']:(p['status'],p['tags'],p['notes'],p['fp_seed'],p['persona_id']) for p in agent.call('profiles.list')}
            seed_scale(home,1000,ids[0]);ui('scale-1000')
            seed_scale(home,10000,ids[0]);ui('scale-10000')
            ui('preferences')
            close();agent.start()
            assert len(agent.call('profiles.list'))==10003
            print('PROFILE_WORKSPACE_RUNTIME: PASS (real packaged UI/IPC/SQLite, scoped preferences/restart, bulk conflict/retry/undo, 1k/10k virtual list, no provider traffic or user-data write)')
        finally:
            try:
                close()
            finally:
                if args.switching:
                    for name in ['desktop.log','runtime.log']:
                        if (home/name).exists():Path('dist-win',f'environment-switch-{name}').write_bytes((home/name).read_bytes())

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--agent',type=Path,required=True)
    p.add_argument('--desktop',type=Path,required=True)
    p.add_argument('--core',type=Path)
    p.add_argument('--transfer',action='store_true',help='Exercise existing encrypted project export/import, wrong-password recovery and independent restored-data readback')
    p.add_argument('--groups',action='store_true')
    p.add_argument('--activity',action='store_true',help='Use --build-ui to verify retained URL privacy with a disposable history and no browser core')
    p.add_argument('--preview-zoom',action='store_true',help='Run the thousand-row preview keyboard matrix without the timing suite')
    p.add_argument('--group-performance',action='store_true',help='Measure grouped list interactions in a fresh 100-group, 10k-row project')
    p.add_argument('--build-ui',action='store_true',help='Build and serve an isolated production UI for debug Tauri workspace tests')
    for flag in ('group-creation','csv-proxies','vendor-proxies','xlsx','continuity','switching'):
        p.add_argument('--'+flag,action='store_true')
    args=p.parse_args()
    other_modes=any((args.groups,args.group_creation,args.xlsx,args.csv_proxies,args.vendor_proxies,args.switching,args.continuity,args.transfer))
    if args.activity and (not args.build_ui or args.core or other_modes or args.group_performance or args.preview_zoom):
        p.error('Run --activity with --build-ui and without a core or other scenarios')
    if args.group_performance or args.preview_zoom:
        if other_modes:
            p.error('Run the group scale fixture separately from other scenarios')
    if (args.continuity or args.switching) and not args.core:p.error('--continuity/--switching requires --core for actual launch acceptance')
    run(args)
