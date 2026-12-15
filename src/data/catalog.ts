export interface CloudRegion {
  id: string;
  name: string;
  country: string;
  latencySimMs: number;
}

export const SIMULATED_REGIONS: CloudRegion[] = [
  { id: "nyc1", name: "New York", country: "United States", latencySimMs: 14 },
  { id: "sfo3", name: "San Francisco", country: "United States", latencySimMs: 28 },
  { id: "lon1", name: "London", country: "United Kingdom", latencySimMs: 19 },
  { id: "ams3", name: "Amsterdam", country: "Netherlands", latencySimMs: 21 },
  { id: "fra1", name: "Frankfurt", country: "Germany", latencySimMs: 22 },
  { id: "sgp1", name: "Singapore", country: "Singapore", latencySimMs: 42 },
  { id: "nbo1", name: "Nairobi", country: "Kenya", latencySimMs: 16 },
];

export interface DropletPlan {
  id: string;
  name: string;
  tagline: string;
  vcpus: number;
  ramMb: number;
  diskGb: number;
  simulatedMonthlyCost: number;
}

export const DROPLET_PLANS: DropletPlan[] = [
  {
    id: "basic",
    name: "Basic",
    tagline: "Linux fundamentals, SSH, Nginx static sites",
    vcpus: 1,
    ramMb: 1024,
    diskGb: 20,
    simulatedMonthlyCost: 6,
  },
  {
    id: "starter",
    name: "Starter",
    tagline: "Web servers, Node.js, Python APIs & PostgreSQL",
    vcpus: 1,
    ramMb: 2048,
    diskGb: 25,
    simulatedMonthlyCost: 12,
  },
  {
    id: "developer",
    name: "Developer",
    tagline: "Docker Compose stacks, full-stack builds & CI labs",
    vcpus: 2,
    ramMb: 4096,
    diskGb: 40,
    simulatedMonthlyCost: 24,
  },
  {
    id: "performance",
    name: "Performance",
    tagline: "Multi-container workloads and heavy compilation",
    vcpus: 4,
    ramMb: 8192,
    diskGb: 80,
    simulatedMonthlyCost: 48,
  },
];

export interface LessonItem {
  id: string;
  course: string;
  title: string;
  difficulty: "Beginner" | "Intermediate" | "Advanced";
  objective: string;
  explanation: string;
  steps: string[];
  commands: string[];
  hints: string[];
  validatable: boolean;
}

export interface ChallengeItem {
  id: string;
  title: string;
  difficulty: "Beginner" | "Intermediate" | "Advanced";
  summary: string;
  objectives: string[];
  hints: string[];
  supportsFaultInjection?: boolean;
}

export const LEARNING_LESSONS: LessonItem[] = [
  {
    id: "linux-files",
    course: "Linux Fundamentals",
    title: "Filesystem Navigation & File Creation",
    difficulty: "Beginner",
    objective: "Create a structured workspace directory and write files using standard POSIX tools.",
    explanation:
      "Every Linux server stores user data under /home/<user>, system configuration under /etc, logs under /var/log, and web assets under /var/www. Mastering mkdir, cd, ls, and redirection is essential for server administration.",
    steps: [
      "Open the Terminal tab connected to a running Ubuntu Droplet.",
      "Create the directory ~/cloudlab-practice.",
      "Create a non-empty file ~/cloudlab-practice/hello.txt.",
      "Inspect the directory contents with ls -la ~/cloudlab-practice and click Validate.",
    ],
    commands: [
      "mkdir -p ~/cloudlab-practice",
      "echo 'Hello from local Ubuntu Server!' > ~/cloudlab-practice/hello.txt",
      "ls -la ~/cloudlab-practice && cat ~/cloudlab-practice/hello.txt",
    ],
    hints: [
      "Use `mkdir -p ~/cloudlab-practice` so parent directories are created automatically.",
      "Ensure `hello.txt` is not empty: `echo 'ready' > ~/cloudlab-practice/hello.txt`.",
    ],
    validatable: true,
  },
  {
    id: "linux-permissions",
    course: "Linux Fundamentals",
    title: "Permissions, Ownership & Executable Scripts",
    difficulty: "Beginner",
    objective: "Create a shell script and apply proper execute permissions using chmod.",
    explanation:
      "Linux controls read (4), write (2), and execute (1) bits separately for owner, group, and others. Deployment scripts must be marked executable before systemd or cron can run them.",
    steps: [
      "Create ~/cloudlab-practice/deploy.sh with a bash shebang.",
      "Make the script executable with chmod 755 (or chmod +x).",
      "Execute the script and validate its permissions inside Ubuntu.",
    ],
    commands: [
      "mkdir -p ~/cloudlab-practice",
      "printf '#!/usr/bin/env bash\\necho Deploying...\\n' > ~/cloudlab-practice/deploy.sh",
      "chmod 755 ~/cloudlab-practice/deploy.sh",
      "~/cloudlab-practice/deploy.sh",
    ],
    hints: [
      "Check current permissions using `stat -c '%a' ~/cloudlab-practice/deploy.sh`.",
      "Mode 755 grants rwx to owner and r-x to group and others.",
    ],
    validatable: true,
  },
  {
    id: "admin-packages",
    course: "Server Administration",
    title: "Package Management with APT",
    difficulty: "Beginner",
    objective: "Update Ubuntu package indexes and install essential diagnostic packages (htop, jq).",
    explanation:
      "Ubuntu Server uses APT to fetch cryptographically signed packages from official repositories. Always run `apt update` before installing new tools.",
    steps: [
      "Refresh APT metadata with sudo apt update.",
      "Install htop (interactive process viewer) and jq (JSON processor).",
      "Verify both binaries are in PATH and click Validate.",
    ],
    commands: [
      "sudo apt update",
      "sudo apt install -y htop jq",
      "which htop jq",
    ],
    hints: [
      "The `-y` flag confirms installation non-interactively.",
      "Verify with `jq --version`.",
    ],
    validatable: true,
  },
  {
    id: "web-nginx",
    course: "Web Hosting",
    title: "Install Nginx & Serve a Custom Website",
    difficulty: "Beginner",
    objective: "Install Nginx, publish a custom HTML page, and access it from your Windows browser via port forwarding.",
    explanation:
      "Nginx is a high-performance HTTP server and reverse proxy. VirtualBox forwards your Droplet's HTTP port (e.g. localhost:8080) directly to Ubuntu port 80.",
    steps: [
      "Install nginx using apt.",
      "Ensure the nginx systemd service is enabled and running.",
      "Replace /var/www/html/index.html with your own custom HTML page.",
      "Open http://localhost:<httpPort> in your Windows browser and click Validate.",
    ],
    commands: [
      "sudo apt update && sudo apt install -y nginx",
      "sudo systemctl enable --now nginx",
      "echo '<h1>Deployed on CloudLab Ubuntu!</h1>' | sudo tee /var/www/html/index.html",
      "curl -I http://127.0.0.1",
    ],
    hints: [
      "Check service health with `systemctl status nginx`.",
      "Make sure you replaced the default 'Welcome to nginx!' text in /var/www/html/index.html.",
    ],
    validatable: true,
  },
  {
    id: "backend-node-python",
    course: "Backend Deployment",
    title: "Reverse Proxy & Production App Services",
    difficulty: "Intermediate",
    objective: "Understand running Node.js or Python (FastAPI/Django) behind Nginx & systemd.",
    explanation:
      "Production apps bind to a local port (e.g., 3000 or 8000), run under a systemd service for automatic restarts, and sit behind Nginx reverse proxy on port 80.",
    steps: [
      "Use the Deployments page to deploy a Node.js or Python Git repository to your Droplet.",
      "Inspect the generated systemd unit with `systemctl list-units 'cloudlab-app-*'`.",
      "Stream application logs with `journalctl -u cloudlab-app-<name> -n 50`.",
    ],
    commands: [
      "systemctl list-units 'cloudlab-app-*'",
      "ss -tulpn",
    ],
    hints: [
      "`ss -tulpn` lists all TCP/UDP ports listening inside Ubuntu.",
    ],
    validatable: false,
  },
  {
    id: "docker-basics",
    course: "Docker",
    title: "Install Docker & Run Your First Container",
    difficulty: "Intermediate",
    objective: "Install Docker Engine inside Ubuntu and launch a running container.",
    explanation:
      "Containers package an application and its runtime dependencies into reproducible OCI images. Running Docker inside your local Ubuntu VM mirrors real cloud production hosts.",
    steps: [
      "Install Docker Engine using Docker's official installation script.",
      "Start a container (for example nginx:alpine on port 8085).",
      "Confirm the container is running with `sudo docker ps` and click Validate.",
    ],
    commands: [
      "curl -fsSL https://get.docker.com | sudo sh",
      "sudo usermod -aG docker $USER",
      "sudo docker run -d --name lab-web -p 8085:80 nginx:alpine",
      "sudo docker ps",
    ],
    hints: [
      "If `docker ps` reports permission denied without sudo, re-login or run with `sudo docker ps`.",
    ],
    validatable: true,
  },
  {
    id: "db-postgres",
    course: "Databases",
    title: "Install PostgreSQL & Provision a Database",
    difficulty: "Intermediate",
    objective: "Install PostgreSQL server on Ubuntu and create the `cloudlab_db` database.",
    explanation:
      "Self-managing PostgreSQL teaches service configuration, pg_hba authentication, roles, and backups before you ever pay for a managed cloud database.",
    steps: [
      "Install postgresql via apt.",
      "Confirm postgresql.service is active.",
      "Create a database named `cloudlab_db` as the postgres user.",
    ],
    commands: [
      "sudo apt update && sudo apt install -y postgresql",
      "sudo systemctl enable --now postgresql",
      "sudo -u postgres createdb cloudlab_db",
      "sudo -u postgres psql -l",
    ],
    hints: [
      "Verify with `sudo -u postgres psql -c '\\l'`.",
    ],
    validatable: true,
  },
  {
    id: "security-ufw",
    course: "Security",
    title: "Host Firewall Hardening with UFW",
    difficulty: "Beginner",
    objective: "Enable Ubuntu's Uncomplicated Firewall (UFW) while preserving SSH access.",
    explanation:
      "Never enable a firewall without allowing SSH (port 22) first—otherwise you lock yourself out! CloudLab's Firewalls view also lets you compare real UFW rules against simulated Cloud Firewalls.",
    steps: [
      "Allow TCP port 22 (SSH) and TCP port 80 (HTTP).",
      "Enable UFW with `sudo ufw --force enable`.",
      "Inspect rules with `sudo ufw status numbered` and click Validate.",
    ],
    commands: [
      "sudo ufw allow 22/tcp",
      "sudo ufw allow 80/tcp",
      "sudo ufw --force enable",
      "sudo ufw status verbose",
    ],
    hints: [
      "Always run `sudo ufw allow 22/tcp` BEFORE `sudo ufw enable`.",
    ],
    validatable: true,
  },
  {
    id: "devops-cicd",
    course: "DevOps",
    title: "Git Workflows, Environment Variables & Automation",
    difficulty: "Intermediate",
    objective: "Practice repeatable Git-based deployments with isolated .env secrets.",
    explanation:
      "Twelve-factor deployments keep configuration in environment variables rather than committed code, automate builds cleanly, and verify health before marking a release live.",
    steps: [
      "Configure a Git deployment in CloudLab's Deployments view with environment variables.",
      "Verify `.env` file permissions (`chmod 600`) inside ~/cloudlab-apps/<app>.",
      "Test zero-guesswork verification via the live forwarded localhost URL.",
    ],
    commands: [
      "ls -la ~/cloudlab-apps/",
    ],
    hints: [
      "Never commit `.env` files to Git repositories.",
    ],
    validatable: false,
  },
];

export const CHALLENGES: ChallengeItem[] = [
  {
    id: "challenge-first-website",
    title: "Deploy Your First Website",
    difficulty: "Beginner",
    summary:
      "Provision a local Ubuntu Droplet, install Nginx over real SSH, publish a custom HTML page, and verify it live in your Windows browser.",
    objectives: [
      "Boot a running Ubuntu Server Droplet",
      "Connect through the interactive CloudLab SSH Terminal",
      "Install and enable Nginx",
      "Replace /var/www/html/index.html with custom HTML",
      "Verify HTTP 200 on your forwarded localhost HTTP port",
    ],
    hints: [
      "Run `sudo apt update && sudo apt install -y nginx`.",
      "Edit `/var/www/html/index.html` using `sudo nano /var/www/html/index.html`.",
      "Ensure UFW is not blocking port 80 (`sudo ufw allow 80/tcp`).",
    ],
  },
  {
    id: "challenge-docker-deploy",
    title: "Docker Container Deployment",
    difficulty: "Intermediate",
    summary:
      "Install Docker Engine on Ubuntu Server and run a containerized web service inside your local VM.",
    objectives: [
      "Install Docker Engine inside Ubuntu",
      "Verify `docker.service` is running",
      "Build or pull an image and start a running container",
      "Inspect container logs and open ports",
    ],
    hints: [
      "Install Docker quickly via `curl -fsSL https://get.docker.com | sudo sh`.",
      "Run a container detached: `sudo docker run -d -p 80:80 nginx:alpine`.",
    ],
  },
  {
    id: "challenge-broken-server",
    title: "Incident Response: Broken Server",
    difficulty: "Advanced",
    summary:
      "CloudLab injects real faults into your Ubuntu VM: broken Nginx config syntax, stopped web daemon, unreadable webroot permissions, and a blocked UFW port. Diagnose and recover the server!",
    objectives: [
      "Inject faults into a running Droplet (take a Snapshot first!)",
      "Run `sudo nginx -t` to locate and fix the broken configuration file",
      "Fix permissions on /var/www/html/index.html (`chmod 644`)",
      "Allow TCP port 80 in UFW (`sudo ufw allow 80/tcp`)",
      "Restart Nginx and confirm HTTP 200 on localhost",
    ],
    hints: [
      "Check `/etc/nginx/conf.d/cloudlab-broken.conf` — a semicolon is missing!",
      "Run `ls -la /var/www/html/index.html` and fix mode `000` with `sudo chmod 644 /var/www/html/index.html`.",
      "Check `sudo ufw status numbered` and delete the `DENY 80/tcp` rule or allow `80/tcp`.",
    ],
    supportsFaultInjection: true,
  },
];
