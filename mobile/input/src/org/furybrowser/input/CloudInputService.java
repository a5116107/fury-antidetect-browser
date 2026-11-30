// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.input;

import android.inputmethodservice.InputMethodService;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

/** Enabled only in Fury-owned AOSP guests, never by the phone management app. */
public final class CloudInputService extends InputMethodService {
    private final Handler main=new Handler(Looper.getMainLooper());
    private volatile boolean alive;
    private boolean editor;
    private LocalServerSocket listener;
    private volatile LocalSocket client;
    private Thread worker;

    @Override public void onCreate(){
        super.onCreate();alive=true;
        try{listener=new LocalServerSocket("org.furybrowser.input");}
        catch(IOException error){alive=false;return;}
        worker=new Thread(this::serve,"fury-input");worker.setDaemon(true);worker.start();
    }
    @Override public void onStartInput(EditorInfo info,boolean restarting){
        super.onStartInput(info,restarting);editor=info!=null&&info.inputType!=InputType.TYPE_NULL;
    }
    @Override public void onFinishInput(){editor=false;super.onFinishInput();}
    @Override public void onUnbindInput(){editor=false;super.onUnbindInput();}
    @Override public boolean onEvaluateInputViewShown(){return false;}
    @Override public boolean onEvaluateFullscreenMode(){return false;}
    private int commit(String text){
        InputConnection target=getCurrentInputConnection();
        if(!alive||!editor||target==null)return InputProtocol.NO_EDITOR;
        try{
            target.beginBatchEdit();
            try{target.finishComposingText();return target.commitText(text,1)?InputProtocol.APPLIED:InputProtocol.REJECTED;}
            finally{target.endBatchEdit();}
        }catch(RuntimeException error){return InputProtocol.REJECTED;}
    }
    private void serve(){
        while(alive){
            try(LocalSocket socket=listener.accept()){
                client=socket;socket.setSoTimeout(3000);
                if(!InputProtocol.trustedPeer(socket.getPeerCredentials().getUid()))continue;
                InputProtocol request=InputProtocol.read(new DataInputStream(socket.getInputStream()));
                // A cancelled pending dispatch must not apply later when the UI
                // thread unblocks. Once dispatch starts, a timeout is unknown.
                AtomicInteger phase=new AtomicInteger(0),result=new AtomicInteger(InputProtocol.UNCONFIRMED);
                CountDownLatch done=new CountDownLatch(1);
                main.post(()->{if(phase.compareAndSet(0,1)){result.set(commit(request.text));done.countDown();}});
                if(!done.await(3,TimeUnit.SECONDS))phase.compareAndSet(0,2);
                request.reply(new DataOutputStream(socket.getOutputStream()),result.get());
            }catch(IOException error){/* No text, connection details or credentials are logged. */}
            catch(InterruptedException error){Thread.currentThread().interrupt();return;}
            finally{client=null;}
        }
    }
    @Override public void onDestroy(){
        alive=false;editor=false;
        try{if(listener!=null)listener.close();}catch(IOException ignored){}
        LocalSocket current=client;try{if(current!=null)current.close();}catch(IOException ignored){}
        if(worker!=null)worker.interrupt();super.onDestroy();
    }
}
