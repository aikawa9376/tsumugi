#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_a_bounded_tightly_packed_layout() {
        assert_eq!(bytes([800,600]),Some(1920000));
        for size in [[0,1],[-1,-1],[i32::MAX,2],[32768,32768]] {
            assert_eq!(bytes(size),None);
        }
    }

    #[test]
    fn a_fragmented_message_delivers_the_same_memory() {
        let (mut out,input)=UnixStream::pair().unwrap();
        let file=allocate(4).unwrap();
        send(&mut out,&file,&crate::Tell::Closed{page:1}).unwrap();
        let mut files=VecDeque::new();
        let mut byte=[0];
        while receive(&input,&mut byte,&mut files).unwrap()==1 && byte!=[b'\n'] {}
        let mut copy=files.pop_front().unwrap();
        assert!(valid(&copy,4));
        assert!(!valid(&copy,8));
        use std::os::unix::fs::FileExt;
        file.write_all_at(b"abcd",0).unwrap();
        use std::io::Read;
        let mut data=[0;4];
        copy.read_exact(&mut data).unwrap();
        assert_eq!(&data,b"abcd");
        assert!(copy.set_len(0).is_err());
    }
}
