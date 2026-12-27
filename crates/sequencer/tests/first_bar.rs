use sequencer::prelude::*;

#[test]
fn first_bar() -> Result<(), Box<dyn std::error::Error>> {
    let click = Sample::mono(vec![0.5], 48_000)?;
    let mut song = Sequencer::new(48_000, 120.)?;
    song.track(click, "x... .... x... ....")?;
    let mut expected = vec![0.; 96_000];
    expected[0] = 0.5;
    expected[48_000] = 0.5;
    assert_eq!(song.render_bars(1)?, expected);
    let mut song = Sequencer::new(48_000, 120.)?;
    song.track(Sample::mono(vec![0.5], 48_000)?, Grid::at(16, [0, 8])?)?;
    assert_eq!(song.render_bars(1)?, expected);
    Ok(())
}
