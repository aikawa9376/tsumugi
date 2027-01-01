use crate::motion;
use eframe::egui::{self,Pos2,Rect,pos2,vec2};
use std::time::Instant;
use tsumugi_core::content::{Area,WindowId};

#[derive(Clone,Copy,PartialEq)]
struct FocusId {
 area:Area,
 window:Option<WindowId>,
 floating:bool,
}

#[derive(Clone,Copy,PartialEq)]
enum Kind { Cursor, Row, PaneEdge, PaneFallback }

#[derive(Clone,Copy,PartialEq)]
pub(crate) struct Anchor {kind:Kind,rect:Rect}
impl Anchor {
 fn fallback(pane:Rect)->Self{
 Self{kind:Kind::PaneFallback,rect:Rect::from_center_size(pos2(pane.center().x,pane.top()+5.),vec2(28.,6.))}
 }
 pub fn row(at:Pos2)->Self{
 Self{kind:Kind::Row,rect:Rect::from_center_size(at,vec2(18.,18.))}
 }
 pub fn cursor(rect:Rect)->Self{
 Self{kind:Kind::Cursor,rect:Rect::from_center_size(rect.center(),rect.size().clamp(vec2(3.,14.),vec2(28.,20.)))}
 }
 fn corners(self)->[Pos2;4]{
 let r=self.rect;
 [r.left_top(),r.right_top(),r.right_bottom(),r.left_bottom()]
 }
}

#[derive(Clone,Copy)]
struct Sample {id:FocusId,anchor:Anchor,pane:Rect}
impl Sample {
 fn jumps(self,next:Self,press:Option<Pos2>)->bool{
 self.id!=next.id && self.anchor.rect.center().distance(next.anchor.rect.center())>=12. && !press.is_some_and(|p|next.pane.contains(p))
 }
}

#[derive(Default)]
pub(crate) struct Tracker{
 previous:Option<Sample>,
 solver:motion::Corners,
}

impl Tracker{
 fn step(&mut self,next:Option<Sample>,press:Option<Pos2>,now:Instant,dt:f32)->bool{
 let old=std::mem::replace(&mut self.previous,next);
 let Some(next)=next else { self.solver.started=None;return false; };
 let target=next.anchor.corners();
 match old {
 Some(old) if old.jumps(next,press)=>{
 self.solver.current=old.anchor.corners();
 self.solver.start(target,now,0.020,0.048);
 }
 Some(old) if old.id==next.id && old.anchor==next.anchor && old.pane==next.pane=>{}
 _=>self.solver.started=None,
 }
 self.solver.advance(target,now,dt)
 }
}
#[cfg(test)]
mod tests {
 use super::*;
 fn sample(area:Area,x:f32)->Sample{
 let pane=Rect::from_min_size(pos2(x,0.),vec2(100.,100.));
 Sample{id:FocusId{area,window:None,floating:false},anchor:Anchor::fallback(pane),pane}
 }
 #[test]
 fn jumps_require_a_different_target_and_exclude_direct_presses(){
 let a=sample(Area::Sidebar,0.);
 let b=sample(Area::Console,12.);
 assert!(a.jumps(b,None));
 assert!(a.jumps(b,Some(pos2(2.,5.))));
 assert!(!a.jumps(b,Some(b.pane.center())));
 assert!(!a.jumps(sample(Area::Console,11.),None));
 assert!(!a.jumps(sample(Area::Sidebar,200.),None));
 assert!(a.jumps(Sample{id:FocusId{floating:true,..a.id},..b},None));
 }
 #[test]
 fn interruptions_clear_history_and_the_clock_stops_at_the_deadline(){
 let a=sample(Area::Sidebar,0.);
 let b=sample(Area::Console,500.);
 let now=Instant::now();
 let mut t=Tracker::default();
 assert!(!t.step(Some(a),None,now,0.));
 assert!(t.step(Some(b),None,now,0.01));
 assert!(!t.step(Some(b),None,now+motion::MAX_DURATION,0.01));
 assert_eq!(t.solver.current,b.anchor.corners());
 assert!(!t.step(None,None,now,0.));
 assert!(!t.step(Some(a),None,now,0.));
 }
 #[test]
 fn compact_targets(){
 let pane=Rect::from_min_size(Pos2::ZERO,vec2(200.,60.));
 let beacon=Anchor::fallback(pane).rect;
 assert_eq!(beacon.center(),pos2(100.,5.));
 assert_eq!(beacon.size(),vec2(28.,6.));
 assert_eq!(Anchor::row(pos2(17.,15.)).rect,Rect::from_min_size(pos2(8.,6.),vec2(18.,18.)));
 assert_eq!(Anchor::cursor(Rect::from_min_size(Pos2::ZERO,vec2(2.,2.))).rect.size(),vec2(3.,14.));
 assert_eq!(Anchor::cursor(pane).rect.size(),vec2(28.,20.));
 }
}
