empty: the entry is empty
multiline: the entry spans several lines; give one command per entry
too_long: the entry is too long; put the work in a script file in the repo and run that
sudo: it uses `sudo` or another privilege escalation; setup commands must not change the machine
system_package: it installs system or global packages; setup commands only prepare the project, so declare the tool as a prerequisite or escalate to the planner
pipe_to_shell: it pipes a download into a shell; put the script in the repo, review it, and run that file
absolute_path: it uses an absolute or home path outside the project; use paths inside the repository
parent_path: it reaches outside the project with `..`; use paths inside the repository
no_file: it does not run a file that exists in your diff or the repo; add the script to the repository (and commit it) and name its path in the command
ignored_file: the file it runs is gitignored, so other worktrees will not have it; commit the script
