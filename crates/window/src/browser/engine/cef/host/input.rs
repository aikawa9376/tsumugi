#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn shortcut_codes_follow_the_key_even_when_shift_changes_its_text(){
    assert_eq!(virtual_key(0x71),81);
    assert_eq!(virtual_key(0x51),81);
    assert_eq!(virtual_key(0x2b),187);
    assert_eq!(virtual_key(0xff51),37);
    assert_eq!(virtual_key(0xffbe),112);
 }
 #[test]
 fn wheel_steps_and_smooth_motion_have_the_same_direction(){
    assert_eq!(wheel(ScrollDirection::Down,(0.,0.)),[0,-120]);
    assert_eq!(wheel(ScrollDirection::Smooth,(0.5,-0.25)),[-60,30]);
 }
}
