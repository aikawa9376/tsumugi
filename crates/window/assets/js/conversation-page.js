(function(){
var opened=new Map(),following=true,top=0,conversation=null;
var earlier=0,askedEarlier=0,pendingPrepend=null,switched=false;
var issueNumbers='[]';
function askEarlier(){
  if(!earlier||askedEarlier===earlier)return;
  askedEarlier=earlier;
  parent.postMessage({tsumugiConversationEarlier:earlier,conversation:conversation},'*');
}
function bottom(){scrollTo(0,document.documentElement.scrollHeight);}
// When each message was said, in the reader's own time: the hour alone for
// today's, the day too for an earlier one's.
function times(root){
  root.querySelectorAll('time[data-at]').forEach(function(t){
    if(t.textContent)return;
    var at=new Date(Number(t.getAttribute('data-at')));
    if(isNaN(at))return;
    var today=new Date().toDateString()===at.toDateString();
    t.textContent=today?at.toLocaleTimeString([],{hour:'2-digit',minute:'2-digit'})
      :at.toLocaleString([],{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit'});
    t.setAttribute('title',at.toLocaleString());
  });
}
// Match the issue boundaries used by the app's Markdown reader. Work on
// rendered text so Markdown formatting does not break a word in two.
function linkIssues(body,numbers){
  var walker=document.createTreeWalker(body,NodeFilter.SHOW_ELEMENT|NodeFilter.SHOW_TEXT);
  var block=null,text='',nodes=[];
  function finish(){
    var ranges=Array.from(text.matchAll(/#[0-9]+/g)).filter(function(m){
      var start=m.index,end=start+m[0].length;
      if(/[a-z0-9_]$/i.test(text.slice(0,start))||/^[a-z0-9_]/i.test(text.slice(end)))return false;
      var prefix=text.slice(0,start).match(/\S*$/u)[0];
      return !prefix.includes('://')&&!/^[^a-z0-9]*(www\.|mailto:)/i.test(prefix)
        &&numbers.has(m[0].slice(1).replace(/^0+/,''));
    });
    var next=0;
    for(var entry of nodes){
      var offset=0,fragment=null;
      while(next<ranges.length&&ranges[next].index<entry.end){
        var m=ranges[next++],start=m.index-entry.start,end=start+m[0].length;
        if(entry.skip||start<0||end>entry.node.data.length)continue;
        fragment=fragment||document.createDocumentFragment();
        fragment.append(entry.node.data.slice(offset,start));
        var link=document.createElement('a');
        link.href='#local-issue-'+m[0].slice(1);
        link.textContent=m[0];
        link.tsumugiLocalIssue=m[0].slice(1).replace(/^0+/,'');
        link.dataset.localIssue=link.tsumugiLocalIssue;
        fragment.append(link);
        offset=end;
      }
      if(fragment){
        fragment.append(entry.node.data.slice(offset));
        entry.node.replaceWith(fragment);
      }
    }
    nodes=[];text='';
  }
  for(var node=walker.nextNode();node;node=walker.nextNode()){
    if(node.nodeType===1){
      if(node.tagName==='BR')finish();
      continue;
    }
    var element=node.parentElement;
    var container=element.closest('p,li,blockquote,td,th,h1,h2,h3,h4,h5,h6,pre,div');
    if(container!==block){finish();block=container;}
    nodes.push({node:node,start:text.length,end:text.length+node.data.length,skip:!!element.closest('a,pre')});
    text+=node.data;
  }
  finish();
}
function updateIssueLinks(thread){
  var numbers=new Set(JSON.parse(issueNumbers));
  thread.querySelectorAll('.conversation-bubble,.conversation-text,.conversation-thought-text').forEach(function(body){
    if(body.tsumugiIssueNumbers===issueNumbers)return;
    body.tsumugiIssueNumbers=issueNumbers;
    body.querySelectorAll('a[data-local-issue]').forEach(function(link){
      if(link.tsumugiLocalIssue)link.replaceWith(link.textContent);
    });
    body.normalize();
    if(numbers.size)linkIssues(body,numbers);
  });
}
// Each block of the thread keeps the HTML it was drawn from, and one that
// comes again unchanged keeps its node. Putting the whole thread in again
// drew every block anew while the session worked: its code showed plain
// until highlighted again and the page flashed with every reply read.
function source(n){return n.nodeType===1?n.outerHTML:n.textContent;}
function kept(thread){
  Array.prototype.forEach.call(thread.childNodes,function(n){n.tsumugiSource=source(n);});
}
window.tsumugiPatch=function(thread,html){
  var t=document.createElement('template');t.innerHTML=html;
  var next=Array.prototype.slice.call(t.content.childNodes);
  var old=Array.prototype.slice.call(thread.childNodes);
  next.forEach(function(n){n.tsumugiSource=source(n);});
  // The button may disappear on the last page. Align the first unchanged
  // block after it, even if a run split across the old cut has grown.
  var reset=switched;
  switched=false;
  if(!reset&&old[0]?.hasAttribute?.('data-conversation-earlier')&&
      (!next[0]?.hasAttribute?.('data-conversation-earlier')||old[1]?.tsumugiSource!==next[1]?.tsumugiSource)){
    var start=next[0]?.hasAttribute?.('data-conversation-earlier')?1:0;
    var positions=new Map();
    var matched=false;
    for(var j=start;j<next.length;j++)positions.set(next[j].tsumugiSource,j);
    for(var k=1;k<old.length;k++){
      var anchor=old[k],at=positions.get(anchor.tsumugiSource);
      if(at===undefined||anchor.nodeType!==1||anchor.classList.contains('conversation-turn-end'))continue;
      matched=true;
      if(at!==k||!start){
        if(!following)pendingPrepend={anchor:anchor,y:anchor.getBoundingClientRect().top};
        var keep=start;
        while(keep<k)thread.removeChild(old[keep++]);
        for(var i=start;i<at;i++)thread.insertBefore(next[i],anchor);
        old=old.slice(k);
        next=next.slice(at);
      }
      break;
    }
    if(!matched)reset=true;
  }
  next.forEach(function(n,i){
    var raw=n.tsumugiSource,was=old[i];
    if(!reset&&was&&was.tsumugiSource===raw)return;
    if(!reset&&!was&&old.length&&n.nodeType===1)n.classList.add("new");
    if(was)thread.replaceChild(n,was);else thread.appendChild(n);
  });
  for(var i=next.length;i<old.length;i++)thread.removeChild(old[i]);
  updateIssueLinks(thread);
};
addEventListener('resize',function(){if(following)bottom();});
addEventListener('scroll',function(){
  var up=scrollY<top;
  top=scrollY;
  var height=document.documentElement.scrollHeight;
  following=height-scrollY-innerHeight<64;
  if(up&&top<=300&&height>innerHeight)askEarlier();
},{passive:true});
addEventListener('wheel',function(e){
  if(e.deltaY<0&&scrollY<=0)askEarlier();
},{passive:true});
document.addEventListener('click',function(e){
  if(e.target&&e.target.closest&&e.target.closest('[data-conversation-earlier]'))askEarlier();
});
// Run before the Markdown page replaces the contents, while the old scroll
// height still tells whether the user was following the latest reply.
addEventListener('message',function(e){
  var m=e.data;
  if(e.source!==parent || !m || m.tsumugiViewer!==1 || typeof m.markdown!=='string')return;
  top=scrollY;
  if(typeof m.conversation==='string' && m.conversation!==conversation){
    conversation=m.conversation;opened.clear();following=true;top=0;
    askedEarlier=0;pendingPrepend=null;switched=true;
  }
  earlier=m.earlier||0;
  if(earlier!==askedEarlier)askedEarlier=0;
  if(Array.isArray(m.issueNumbers))issueNumbers=JSON.stringify(m.issueNumbers);
});
document.addEventListener('toggle',function(e){
  var d=e.target;if(!d.matches||!d.matches('details[data-progress]'))return;
  var id=d.getAttribute('data-progress');
  opened.set(id,d.open);
},true);
document.addEventListener('click',function(e){
  var link=e.target&&e.target.closest&&e.target.closest('a[data-local-issue]');
  if(!link||!link.tsumugiLocalIssue)return;
  e.preventDefault();
  e.stopImmediatePropagation();
  parent.postMessage({tsumugiLocalIssue:link.tsumugiLocalIssue},'*');
},true);
document.addEventListener('click',function(e){
  var button=e.target&&e.target.closest&&e.target.closest('button[data-conversation-picture]');
  if(!button)return;
  e.preventDefault();
  e.stopImmediatePropagation();
  parent.postMessage({tsumugiConversationPicture:button.getAttribute('data-conversation-picture')},'*');
},true);
// The codes of sessions are linked before the page is given them.
document.addEventListener('click',function(e){
  var link=e.target&&e.target.closest&&e.target.closest('a[data-session-code]');
  if(!link)return;
  e.preventDefault();
  e.stopImmediatePropagation();
  parent.postMessage({tsumugiSessionCode:link.getAttribute('data-session-code')},'*');
},true);
document.addEventListener('click',function(e){
  var b=e.target&&e.target.closest&&e.target.closest('[data-conversation-copy]');
  if(b)parent.postMessage({tsumugiConversationCopy:1,text:b.getAttribute('data-conversation-copy')},'*');
});
document.addEventListener('mousedown',function(){
  parent.postMessage({tsumugiConversationFocus:1},'*');
});
document.addEventListener('DOMContentLoaded',function(){
  var thread=document.querySelector('.conversation-thread');
  if(!thread)return;
  conversation=thread.getAttribute('data-conversation');
  earlier=Number(thread.getAttribute('data-earlier'));
  issueNumbers=thread.getAttribute('data-issue-numbers')||'[]';
  kept(thread);
  times(thread);
  updateIssueLinks(thread);
  new MutationObserver(function(){
    times(thread);
    thread.querySelectorAll('details[data-progress]').forEach(function(d){
      d.open=opened.get(d.getAttribute('data-progress'))??(d.getAttribute('data-default')==='open');
    });
    var prepend=pendingPrepend;
    pendingPrepend=null;
    if(following)requestAnimationFrame(bottom);
    else{
      if(prepend)top=scrollY+prepend.anchor.getBoundingClientRect().top-prepend.y;
      scrollTo(0,top);
      top=scrollY;
    }
  }).observe(thread,{childList:true});
  // What is drawn after the replies are put in, as highlighted code or an
  // image read, makes the page taller with no change to its children.
  if(typeof ResizeObserver==='function')new ResizeObserver(function(){
    if(following)bottom();
  }).observe(thread);
  requestAnimationFrame(bottom);
});
})();
