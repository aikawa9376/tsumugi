use super::*;
use std::os::unix::fs::FileExt;
use tsumugi_cef::pictures;

#[cfg(test)]
#[test]
fn only_the_matching_release_allows_a_buffer_to_be_written_again(){
 let mut pool=Pool::default();
 for id in 1..=3 {assert!(pool.write(id,[1,1],&[0;4]).is_some())}
 assert!(pool.write(4,[1,1],&[0;4]).is_none());
 assert!(!pool.release(7));
 assert!(pool.release(2));
 assert!(pool.write(5,[2,1],&[0;8]).is_some());
 assert!(!pool.release(2));
}
