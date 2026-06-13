BINARY_NAME=ble-sensor-exporter
INSTALL_PATH=/usr/local/bin

all: build

build:
	cargo build --release

install: build
	cp target/release/$(BINARY_NAME) $(INSTALL_PATH)/$(BINARY_NAME)
	chmod +x $(INSTALL_PATH)/$(BINARY_NAME)

setup-service:
	cp ble-sensor-exporter.service /etc/systemd/system/
	systemctl daemon-reload
	systemctl enable ble-sensor-exporter
	systemctl restart ble-sensor-exporter

clean:
	cargo clean
