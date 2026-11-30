// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.inputtest;
import android.app.Activity;
import android.os.Bundle;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.text.InputType;
import android.text.Editable;
import android.text.TextWatcher;

/** Real isolated acceptance editor; excluded from both production APKs. */
public final class MainActivity extends Activity {
    @Override public void onCreate(Bundle state){
        super.onCreate(state);
        LinearLayout root=new LinearLayout(this);root.setOrientation(LinearLayout.VERTICAL);
        root.setPadding(24,64,24,24);root.setFocusableInTouchMode(true);root.requestFocus();
        EditText editor=new EditText(this);editor.setContentDescription("Fury input fixture");
        editor.setInputType(InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_FLAG_MULTI_LINE|InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        editor.setMinLines(4);root.addView(editor,new LinearLayout.LayoutParams(-1,-2));
        EditText password=new EditText(this);password.setContentDescription("Fury password fixture");
        password.setInputType(InputType.TYPE_CLASS_TEXT|InputType.TYPE_TEXT_VARIATION_PASSWORD);
        root.addView(password,new LinearLayout.LayoutParams(-1,-2));
        TextView result=new TextView(this);result.setContentDescription("Fury peer boundary");root.addView(result);
        setContentView(root);
        editor.addTextChangedListener(new TextWatcher(){
            private boolean observed;
            public void beforeTextChanged(CharSequence text,int start,int count,int after){}
            public void onTextChanged(CharSequence text,int start,int before,int count){
                if(!observed&&text.length()>0){observed=true;probe(result);}
            }
            public void afterTextChanged(Editable text){}
        });
    }
    private void probe(TextView result){
        new Thread(()->{
            String status="ordinary UID accepted";boolean connected=false;
            try(LocalSocket socket=new LocalSocket()){
                socket.connect(new LocalSocketAddress("org.furybrowser.input",LocalSocketAddress.Namespace.ABSTRACT));
                connected=true;
                socket.setSoTimeout(3000);
                // A trusted peer would read this invalid request before closing;
                // an ordinary app must be disconnected without sending any data.
                if(socket.getInputStream().read()==-1)status="ordinary UID rejected";
            }catch(java.net.SocketTimeoutException error){status="ordinary UID not rejected";}
            catch(java.io.IOException error){
                String reason=String.valueOf(error.getCause())+" "+error.getMessage();
                status=connected||reason.contains("EACCES")||reason.contains("EPERM")||reason.contains("Permission denied")
                    ?"ordinary UID rejected":"bridge unavailable: "+reason;
            }
            String observed=status;runOnUiThread(()->result.setText(observed));
        },"input-boundary-observer").start();
    }
}
