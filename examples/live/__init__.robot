*** Settings ***
Documentation    Slow suites for watching a run live: every step sleeps, so a full run takes about 2½ minutes.
Test Tags    live
Suite Setup    Sleep    1s
