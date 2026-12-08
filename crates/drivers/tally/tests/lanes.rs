//! Quick checks of the target through `harness::lanes` (needs `$SPOCK_BIN`): a correct store
//! passes in both modes, a forced lost update fails with `incr` on both lanes' lines, and
//! truncation (b) keeps the failing round.

use harness::Rng;
use harness::lanes::{Mode, truncate};
use tally_driver::dice::Dice;
use tally_driver::op::Op;
use tally_driver::race::Delays;
use tally_driver::{Bugs, Setup, action, fired, target, walk};

#[test]
fn correct_store_passes_in_both_modes() {
    let dir = std::env::temp_dir().join("tally-correct");
    for setup in [
        Setup::Race {
            bugs: Bugs::NONE,
            delays: Delays::BANK,
        },
        Setup::Dice {
            dice: Dice {
                q: [0.0, 0.0],
                q_t: 0.0,
                eps: 0.0,
            },
        },
    ] {
        for seed in 1..=10 {
            let p = walk(&mut Rng::new(seed), 2, 8);
            assert_eq!(action(&setup.run(&p, &target(), &dir).unwrap()), "pass");
        }
    }
}

#[test]
fn a_forced_lost_update_fails_with_incr_and_truncates_to_its_round() {
    let dir = std::env::temp_dir().join("tally-lost");
    let setup = Setup::Dice {
        dice: Dice {
            q: [1.0, 1.0],
            q_t: 0.0,
            eps: 0.0,
        },
    };
    let p = vec![
        vec![Op::Sum.input(), Op::Incr(0).input(), Op::Incr(1).input()],
        vec![Op::Move(0, 1).input(), Op::Incr(0).input(), Op::Sum.input()],
    ];
    let run = setup.run(&p, &target(), &dir).unwrap();
    assert_eq!(action(&run), "incr");
    assert!(fired(&run, "lost_incr"));
    assert_eq!(run.failing_lines().len(), 2);
    let t = truncate(&p, &run, Mode::Lockstep);
    assert_eq!(t, vec![p[0][..2].to_vec(), p[1][..2].to_vec()]);
}
